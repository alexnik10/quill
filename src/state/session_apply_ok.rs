//! OK routing: maps TDLib acknowledgements onto per-purpose handlers.
use super::*;

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_ok(
        &mut self,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        _seq: u64,
    ) {
        self.settle_own_reaction(extra, false);
        if let Some(id) = extra {
            self.settle_draft_save(id);
            self.settle_group_save(id);
        }
        self.settle_direct_messages_ok(pending);
        if let Some(pending) = pending
            && let RequestPurpose::Bots(BotsPurpose::StopPendingMessage { topic_id, draft_id }) =
                pending.purpose
            && let Some(chat_id) = pending.chat_id
        {
            self.finish_pending_bot_stop(chat_id, topic_id, draft_id);
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::LoadSavedMessagesTopics
        {
            self.threads.saved.page_answered(pending.id);
        }
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::Groups(GroupsPurpose::AnswerSharingRequest { .. })
            )
        {
            self.groups.private_sharing.answer_settled(pending.id);
        }
        if let Some(pending) = pending {
            self.decision_settled(pending.id);
            self.groups.member_action_confirmed(pending.id);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::RemoveSavedNotificationSound) {
            self.mark_saved_sounds_stale();
        }
        self.apply_profile_music_ok(pending);
        self.apply_proxy_ok(pending);
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::Settings(SettingsPurpose::SetSenderBlockList { .. })
            )
        {
            // Answered: a page the block or unblock replaced is asked again.
            self.settings.block_note.settled(pending.id);
            self.settings.block_change_landed(Some(pending.id));
        }
        if let Some(request) = extra
            && matches!(
                pending.map(|p| p.purpose),
                Some(
                    RequestPurpose::SetPinnedForumTopics
                        | RequestPurpose::Threads(
                            ThreadsPurpose::ReadAllForumTopicMentions { .. }
                                | ThreadsPurpose::ReadAllForumTopicReactions { .. }
                                | ThreadsPurpose::ReadAllForumTopicPollVotes { .. }
                                | ThreadsPurpose::UnpinAllForumTopicMessages { .. }
                        )
                )
            )
        {
            self.topic_action_answered(
                request,
                pending.map(|p| p.asked_in).unwrap_or_default(),
                true,
            );
        }
        self.apply_gift_code_ok(pending);
        self.apply_giveaway_ok(pending);
        self.apply_gift_manage_ok(pending);
        self.apply_ton_wallet_ok(pending);
        self.apply_earn_ok(pending);
        self.apply_paid_reaction_ok(pending);
        self.apply_passkeys_ok(pending);
        self.apply_boost_settings_ok(pending);
        self.apply_web_app_ok(pending);
        self.apply_owned_bots_ok(pending);
        self.apply_privacy_data_ok(pending);
        self.apply_business_ok(pending);
        self.apply_quick_replies_ok(pending);
        self.apply_business_extra_ok(pending);
        self.apply_sticker_creator_ok(pending);
        self.apply_gift_market_ok(pending);
        self.apply_stories_ok(pending);
        // A page of a direct messages chat's conversations answered: the
        // next one may be asked.
        if let Some(pending) =
            pending.filter(|p| p.purpose == RequestPurpose::LoadDirectMessagesChatTopics)
            && let Some(chat_id) = pending.chat_id
        {
            self.threads
                .direct
                .page_answered(chat_id.0, Some(pending.id));
        }
        self.apply_share_theme_ok(pending);
        self.apply_group_type_ok(pending);
        self.apply_ai_compose_ok(pending);
        self.apply_hang_up_ok(pending);
        self.settle_group_paging(pending, false);
        self.apply_communities_ok(pending);
        self.settle_permissions_save(pending);
        self.apply_backgrounds_ok(pending);
        self.settle_notification_save(pending, false);
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::Messages(MessagesPurpose::EditMessageSchedulingState {
                message_id,
                scheduling,
            })) => {
                self.finish_scheduling_edit(pending.and_then(|p| p.chat_id), message_id, scheduling)
            }
            Some(RequestPurpose::DeleteAllCallMessages) => {
                // The list starts over, a page in flight with it: it still
                // lists the calls just deleted.
                if let Some(pending) = pending {
                    self.calls.recent_calls.clear_done(pending.id);
                }
            }
            Some(RequestPurpose::DeleteChatMessagesBySender) => {
                self.messages
                    .message_action_note
                    .push("messages deleted".into());
            }
            Some(RequestPurpose::ReportSupergroupSpam) => {
                self.messages
                    .message_action_note
                    .push("spam reported".into());
            }
            // Forum extras and Saved Messages sublists (batch B16).
            Some(RequestPurpose::Threads(ThreadsPurpose::DeleteSavedMessagesTopicHistory {
                topic_id,
            })) => {
                self.remove_saved_topic(topic_id);
            }
            Some(RequestPurpose::Threads(ThreadsPurpose::ReadAllForumTopicMentions {
                forum_topic_id,
            })) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.clear_topic_marks(chat_id, forum_topic_id, true);
                }
            }
            Some(RequestPurpose::Threads(ThreadsPurpose::ReadAllForumTopicReactions {
                forum_topic_id,
            })) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.clear_topic_marks(chat_id, forum_topic_id, false);
                }
            }
            Some(RequestPurpose::Messages(MessagesPurpose::DeleteMessageReactionsFromSender {
                message_id,
                sender,
            })) => {
                self.messages
                    .message_action_note
                    .push("reaction deleted".into());
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.drop_reactor_from_audience(chat_id, MessageId(message_id), sender);
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::TransferChatOwnership { user_id })) => {
                self.finish_ownership_transfer(
                    pending.map(|p| p.id),
                    user_id,
                    pending.and_then(|p| p.chat_id).map(|c| c.0),
                );
            }
            _ => {}
        }
        // Slice A3: a `terminateSession` /
        // `terminateAllOtherSessions` succeeded — keep the old
        // cache visible and mark it stale so the driver refetches
        // the authoritative answer on this same ingest (the
        // `saved_sounds_stale` pattern). No optimistic deletion:
        // the terminated row stays until the server-confirmed
        // list replaces it.
        if matches!(
            pending.map(|p| p.purpose),
            Some(
                RequestPurpose::Settings(SettingsPurpose::TerminateSession { .. })
                    | RequestPurpose::TerminateAllOtherSessions
            )
        ) {
            self.settings.sessions_op.changed(pending.map(|p| p.id));
            self.settings.sessions.clear_error();
            if let Some(asked) = pending {
                self.settings.sessions_note.settled(asked.id);
            }
        }
        // Slice A4: a `toggleSessionCanAcceptSecretChats` /
        // `toggleSessionCanAcceptCalls` succeeded — same stale
        // pattern: the toggled value comes back in the
        // authoritative refetch, never from an optimistic flip.
        if matches!(
            pending.map(|p| p.purpose),
            Some(
                RequestPurpose::Settings(SettingsPurpose::ToggleSessionSecretChats { .. })
                    | RequestPurpose::Settings(SettingsPurpose::ToggleSessionCalls { .. })
            )
        ) {
            self.settings.sessions_op.changed(pending.map(|p| p.id));
            self.settings.sessions.clear_error();
            if let Some(asked) = pending {
                self.settings.sessions_note.settled(asked.id);
            }
        }
        if let Some(RequestPurpose::Settings(SettingsPurpose::SetDefaultAutoDelete { seconds })) =
            pending.map(|p| p.purpose)
        {
            self.settings
                .default_auto_delete
                .answered(pending.map(|p| p.id), seconds);
        }
        // Slice A7: a `setAccountTtl` succeeded — the server
        // confirmed the write of exactly the sent value, so it
        // is stored directly (not an optimistic guess). A
        // `deleteAccount` success needs no local state change:
        // the authoritative teardown arrives via TDLib's own
        // `updateAuthorizationState` → `Closed` (`set_auth`
        // invalidates the account there). Both clear the
        // in-flight flag and any stale error.
        if let Some(RequestPurpose::Settings(SettingsPurpose::SetAccountTtl { days })) =
            pending.map(|p| p.purpose)
        {
            // Only the write in flight is confirmed by its own `ok`.
            if self.settings.account_write.request() == pending.map(|p| p.id) {
                self.settings.account_ttl.pushed(days);
            }
        }
        self.settings.account_write.settle(pending.map(|p| p.id));
        // Slice A8: a `checkPhoneNumberCode` succeeded: the server
        // completed the number change of the number the code was sent to,
        // so the own user's `phone_number` is updated directly (not an
        // optimistic guess: the `ok` confirms it; the authoritative
        // `updateUser` that follows lands the same value idempotently).
        // Only the check the flow waits for ends it. The send or resend
        // still out is dropped: a late answer must not resurrect the
        // completed flow (re-write phone/timeout or park a phantom error
        // after the number already changed).
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::CheckPhoneNumberCode
            && let Some((target, out)) = self.auth_state.change_number.checked(pending.id)
        {
            if let Some(my_id) = self.my_user_id
                && let Some(me) = self.users.get_mut(&my_id)
            {
                me.phone_number = target;
            }
            for request in out {
                self.requests.take(request);
            }
        }
        self.settle_participant_mute_toggle(pending);
        // Slice S4: a `setAutoDownloadSettings` succeeded — apply
        // the confirmed sent settings (the `ok` carries none, so
        // they ride the purpose); the error clears and the driver
        // persists on this ingest (`data_storage_dirty`).
        if let Some(RequestPurpose::Settings(SettingsPurpose::SetAutoDownloadSettings {
            network,
            settings,
        })) = pending.map(|p| p.purpose)
        {
            *self.settings.data_storage.for_network_mut(network) = settings;
            self.settings.data_storage.seeded = crate::data_settings::PresetsSeed::Seeded;
            self.settings.data_storage_disk = DataStorageDisk::Due;
        }
        // Batch 4: a `confirmSession` / `terminateSession` for the
        // new-login alert succeeded.
        if let Some(RequestPurpose::Settings(SettingsPurpose::ReviewUnconfirmedSession {
            ..
        })) = pending.map(|p| p.purpose)
        {
            self.finish_login_review(pending.map(|p| p.id), None);
        }
        // Batch 4: terms accepted.
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::AcceptTermsOfService)
        ) {
            // Only the terms that were accepted: newer ones pushed while
            // the request was out stay for the user to answer.
            let accepted = pending.and_then(|p| p.subject_id());
            self.settings.notices.terms.accepted(accepted);
        }
        // Batch 6: a 2FA step answered `ok` (cancel reset, login email
        // code check).
        if let Some(RequestPurpose::Auth(AuthPurpose::PasswordStateOp { op })) =
            pending.map(|p| p.purpose)
        {
            self.apply_password_op_ok(op, pending.map(|p| p.id));
        }
        // Slice A4: a `disconnectWebsite` /
        // `disconnectAllWebsites` succeeded — same stale pattern
        // on the websites list.
        if matches!(
            pending.map(|p| p.purpose),
            Some(
                RequestPurpose::Settings(SettingsPurpose::DisconnectWebsite { .. })
                    | RequestPurpose::DisconnectAllWebsites
            )
        ) {
            self.settings.websites_op.changed(pending.map(|p| p.id));
            self.settings.connected_websites.clear_error();
            if let Some(asked) = pending {
                self.settings.websites_note.settled(asked.id);
            }
        }
        // Slice `parity:bots-payment-recurring`: an
        // `editStarSubscription` / `reuseStarSubscription` succeeded —
        // same stale pattern: the old cache stays visible until the
        // server-confirmed refetch replaces it (never optimistic).
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::EditStarSubscription | RequestPurpose::ReuseStarSubscription
            )
        {
            self.payments.star_subscriptions.edit_done(pending.id);
        }
        // `toggleGiftIsSaved` / `sellGift` succeeded: refetch the list from
        // the server (the connect driver does it on the same ingest) and,
        // after a conversion, the Stars balance.
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::Payments(PaymentsPurpose::ToggleGiftSaved { .. })) => {
                self.payments.hub.received.op.changed(pending.map(|p| p.id));
                self.payments.hub.received.notice = None;
            }
            Some(RequestPurpose::SellGift) => {
                self.payments.hub.received.op.changed(pending.map(|p| p.id));
                self.payments.hub.received.notice = None;
                // The panel and the box close only when they are still the
                // sold gift's: the user may have opened another meanwhile.
                let sold = pending.and_then(|p| p.subject_id());
                self.payments.hub.received.view.close_if_selected(sold);
                self.payments.hub.stars.page.invalidate();
            }
            _ => {}
        }
        // Slice S8: a sticker-set mutation succeeded — invalidate
        // the affected cache so the next fetch shows the
        // server-confirmed list instead of a stale one.
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::AddFavoriteSticker | RequestPurpose::RemoveFavoriteSticker)
        ) {
            self.stickers.stickers.favorites.clear();
            // A fetch out from before the change would carry the old list.
            self.stickers.stickers.lists.favorites = crate::state::fetch::Fetch::Idle;
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::ClearRecentStickers)
        ) {
            self.stickers.stickers.recent.clear();
            self.stickers.stickers.lists.recent = crate::state::fetch::Fetch::Idle;
        }
        if let Some(pending) = pending {
            self.stickers.stickers.changes.settled(pending.id);
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::ChangeStickerSet | RequestPurpose::ReorderInstalledStickerSets)
        ) {
            self.invalidate_installed_sticker_sets();
        }
        if let Some(RequestPurpose::Stickers(StickersPurpose::ManageStickerSet {
            set_id,
            installed,
            ..
        })) = pending.map(|p| p.purpose)
        {
            if let Some(request) = pending.map(|p| p.id) {
                self.finish_sticker_batch_item(request, true);
                self.finish_set_change(request, set_id, true);
            }
            for sets in [
                &mut self.stickers.stickers.trending.sets,
                &mut self.stickers.stickers.search.sets,
            ] {
                for set in sets.iter_mut().filter(|set| set.id == set_id) {
                    set.is_installed = installed;
                }
            }
            self.stickers.stickers.sets.clear();
            // A fetch out asked before the change: its answer predates it.
            self.stickers.stickers.lists.installed.outdate();
            self.stickers.stickers.lists.archived = crate::state::fetch::Fetch::Idle;
            self.stickers.stickers.archived = Default::default();
            if self.stickers.stickers.tab == StickerTab::Archived {
                self.stickers.stickers.selection = StickerSelection::default();
            }
        }
        self.finish_mask_mutation(pending);
        // Slice S10: emoji mutations invalidate emoji caches (see emoji.rs).
        self.invalidate_emoji_caches(pending.map(|p| p.purpose), pending.map(|p| p.id));
        // Slice S9: a saved-GIF mutation (`addSavedAnimation` /
        // `removeSavedAnimation`) succeeded — drop the saved list so
        // the panel refetches the server-confirmed list instead of
        // a stale one.
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::AddSavedAnimation | RequestPurpose::RemoveSavedAnimation)
        ) {
            self.stickers.gifs.animations.clear();
            self.stickers.gifs.saved_forgotten();
            self.stickers.gifs.save_settled(pending.map(|p| p.id));
        }
        // Phase C3a: a successful `leaveGroupCall` /
        // `endGroupCall` drops the tracked call (the `ok`
        // confirms the server side; `updateGroupCall`
        // `!is_active` is the backstop).
        match pending.map(|p| p.purpose) {
            Some(
                RequestPurpose::Calls(CallsPurpose::LeaveGroupCall { group_call_id })
                | RequestPurpose::Calls(CallsPurpose::EndGroupCall { group_call_id }),
            ) if self
                .calls
                .active_group_call
                .as_ref()
                .is_some_and(|c| c.id == group_call_id) =>
            {
                self.leave_group_call_local();
            }
            // Phase C2h: the server confirmed revocation — drop
            // the cached link so the UI stops showing it.
            Some(RequestPurpose::Calls(CallsPurpose::RevokeVideoChatInviteLink {
                group_call_id,
            })) if self
                .calls
                .active_group_call
                .as_ref()
                .is_some_and(|c| c.id == group_call_id) =>
            {
                if let Some(tracked) = self.calls.active_group_call.as_mut() {
                    tracked.share_links = Default::default();
                }
            }
            // Slice G2: forum-topic mutations confirmed — the
            // topic list is fetched again, and stays on screen meanwhile.
            Some(
                RequestPurpose::Threads(ThreadsPurpose::EditForumTopic { .. })
                | RequestPurpose::Threads(ThreadsPurpose::ToggleForumTopicClosed { .. })
                | RequestPurpose::Threads(ThreadsPurpose::ToggleForumTopicPinned { .. })
                | RequestPurpose::Threads(ThreadsPurpose::DeleteForumTopic { .. })
                | RequestPurpose::ToggleGeneralForumTopicHidden,
            ) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.forum_topics_changed(chat_id, pending.map(|p| p.purpose));
                }
            }
            // Slice G2: welcome-message mutations confirmed —
            // drop the cached pack so the dialog refetches it.
            Some(
                RequestPurpose::AddChatWelcomeMessage
                | RequestPurpose::Groups(GroupsPurpose::EditChatWelcomeMessage { .. })
                | RequestPurpose::Groups(GroupsPurpose::DeleteChatWelcomeMessage { .. }),
            ) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.groups.welcome_messages.remove(&chat_id.0);
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::SetSupergroupMainProfileTab {
                supergroup_id,
                tab,
            })) => {
                if let Some(info) = self.groups.supergroup_full_infos.get_mut(&supergroup_id) {
                    info.profile.main_profile_tab = Some(tab);
                }
            }
            // Slice (communities backend core): a
            // `setCommunityName` succeeded — drop the cached
            // full-info pack so the driver refetches it; the new
            // name itself arrives via `updateCommunity`.
            Some(RequestPurpose::SetCommunityName) => {
                if let Some(community_id) = pending.and_then(|p| p.community_id()) {
                    self.groups.community_full_infos.outdate(community_id);
                }
            }
            // TDLib 1.8.68: a deleted community is gone for everyone —
            // drop it and its pack. (TDLib pushes the resulting
            // `updateCommunity` before this `ok`; a later one with
            // `have_access = false` is filtered out of the hub.)
            Some(RequestPurpose::DeleteCommunity) => {
                if let Some(community_id) = pending.and_then(|p| p.community_id()) {
                    self.groups.communities.remove(&community_id);
                    self.groups.community_full_infos.remove(&community_id);
                }
            }
            // Phase 9.5: a posted-story management call landed —
            // clear the spinner; the edited story itself arrives
            // via `updateStory`.
            Some(
                RequestPurpose::EditStory
                | RequestPurpose::EditStoryCover
                | RequestPurpose::SetStoryPrivacySettings,
            ) => {
                if let Some(pending) = pending {
                    self.stories.manage.settle(pending.id, None);
                }
            }
            // Phase 9.7: `reorderStoryAlbums` confirmed — apply
            // the sent album order (correlated via
            // `Correlation::StoryAlbum`); albums missing from
            // the order keep their relative order at the end.
            Some(RequestPurpose::ReorderStoryAlbums) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(order) = pending.and_then(|p| p.story_ids().map(<[i32]>::to_vec))
                    && let Some(albums) = self.stories.albums.get_mut(&chat_id.0)
                {
                    let mut reordered = Vec::with_capacity(albums.len());
                    for id in &order {
                        if let Some(album) = albums.iter().find(|a| a.id == *id) {
                            reordered.push(album.clone());
                        }
                    }
                    for album in albums.drain(..) {
                        if !reordered.iter().any(|a| a.id == album.id) {
                            reordered.push(album);
                        }
                    }
                    *albums = reordered;
                }
                self.succeed_story_page_op(pending);
            }
            // Phase 9.7: `deleteStoryAlbum` confirmed — drop the
            // album (correlated via
            // `PendingRequest::story_album_id`) and its cached
            // story ids.
            Some(RequestPurpose::DeleteStoryAlbum) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(album_id) = pending.and_then(|p| p.story_album_id())
                {
                    if let Some(albums) = self.stories.albums.get_mut(&chat_id.0) {
                        albums.retain(|a| a.id != album_id);
                    }
                    self.stories.album_stories.remove(&(chat_id.0, album_id));
                }
                self.succeed_story_page_op(pending);
            }
            // Phase 9.7: `setChatPinnedStories` confirmed — the
            // sent story ids (correlated via
            // `Correlation::StoryAlbum`) are the new pinned
            // list.
            Some(RequestPurpose::SetChatPinnedStories) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(ids) = pending.and_then(|p| p.story_ids().map(<[i32]>::to_vec))
                {
                    self.stories
                        .chat_page_stories
                        .entry(chat_id.0)
                        .or_default()
                        .pinned_story_ids = ids;
                }
                self.succeed_story_page_op(pending);
            }
            // B14: `setCloseFriends` confirmed — the ids it carried are the
            // new list.
            Some(RequestPurpose::SetCloseFriends) => {
                if let Some(ids) = pending.and_then(|p| p.user_ids().map(<[i64]>::to_vec)) {
                    self.stories.close_friends = CloseFriendsList::Ready(ids);
                }
                self.succeed_story_page_op(pending);
            }
            // B14: hide / unhide and post-to-profile ride on TDLib's own
            // `updateChatActiveStories` / `updateStory`; `ok` only ends the
            // status line.
            Some(RequestPurpose::SetChatActiveStoriesList) => {
                self.succeed_story_page_op(pending);
            }
            Some(RequestPurpose::ToggleStoryIsPostedToChatPage) => {
                self.succeed_story_page_op(pending);
            }
            _ => {}
        }
        // Phase C2i: `sendCallLog` confirmed — the log upload for
        // the ended call succeeded.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::SendCallLog
            && let Some(summary) = self.calls.summary.as_mut()
            && summary.log == CallUpload::Sending(pending.id)
        {
            summary.log = CallUpload::Uploaded;
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::SendCallDebugInformation
            && let Some(summary) = self.calls.summary.as_mut()
            && summary.debug_information == CallUpload::Sending(pending.id)
        {
            summary.debug_information = CallUpload::Uploaded;
        }
        // `sendCallRating` confirmed: the card says thanks.
        if let Some(RequestPurpose::SendCallRating) = pending.map(|p| p.purpose)
            && let Some(summary) = self.calls.summary.as_mut()
            && let Some(pending) = pending
            && summary.rating.sends(pending.id)
        {
            summary.rating = CallRating::Rated;
        }
        // Slice S3: `setReadDatePrivacySettings` confirmed — clear
        // the optimistic spinner (the value itself was set at
        // send time). `setUserPrivacySettingRules` /
        // `setMessageSenderBlockList` are fully optimistic: a
        // confirming `ok` needs no state change; failures are
        // handled in the error arm below.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::SetReadDatePrivacy
        {
            self.settings.read_date.set_confirmed(pending.id);
        }
        // `resetAllNotificationSettings` needs nothing here: TDLib sends
        // `updateScopeNotificationSettings` for each scope it reset before
        // its `ok` (`Requests::on_request` resets, then `send_result`), and
        // a scope it left alone is already right. Clearing the cache here
        // wiped those fresh values and left the page on "Loading…".
        // A short OK is not exhaustion; 404 is. A page that went through
        // ends the wait after an earlier failure.
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::LoadChats) => self.chat_list.main_paging.page_ok(extra),
            Some(RequestPurpose::LoadArchiveChats) => self.chat_list.archive_paging.page_ok(extra),
            Some(RequestPurpose::LoadFolderChats) => {
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    self.chat_list.folder_page_ok(folder_id, extra);
                }
            }
            _ => {}
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::DeleteChatFolder)
            && let Some(folder_id) = pending.and_then(|p| p.folder_id())
        {
            // Parity slice: `deleteChatFolder` confirmed — drop the
            // tab and any cached spec. `updateChatFolders` stays the
            // source of truth and will confirm.
            self.chat_list.chat_folders.retain(|f| f.id != folder_id);
            self.chat_list.folder_specs.remove(&folder_id);
            self.chat_list.folder_paging.remove(&folder_id);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::ProcessChatFolderNewChats)
            && let Some(folder_id) = pending.and_then(|p| p.folder_id())
        {
            // The offer is answered (joined or hidden): the bar goes.
            self.chat_list.folder_new_chats.remove(&folder_id);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::AddChatToList) {
            // "Add to folder" changed some folder's chats; the answer
            // does not say which, so every cached spec is refetched.
            self.chat_list.mark_specs_stale();
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::ToggleHasSponsoredMessagesEnabled)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.accept_sponsored_hidden(chat_id);
        }
        if let Some(view) = pending.filter(|p| p.purpose == RequestPurpose::ViewSponsoredMessages)
            && let Some(chat_id) = view.chat_id
        {
            self.settle_sponsored_views(chat_id, view.id, true);
        }
        if let Some(viewed) = pending.filter(|p| p.purpose == RequestPurpose::ViewMessages)
            && let Some(chat_id) = viewed.chat_id
        {
            self.commit_viewed(chat_id, viewed.id);
        }
        // Phase D3b: `setChatMemberStatus` confirmed. TDLib sends
        // `updateChatMember` to bots only (td_api.tl), so the change
        // is ours to apply: the cached admin list and the member's
        // rights are dropped and the lists go `Stale`, which the poll turns
        // into a refetch of what is on screen.
        if let Some(RequestPurpose::Groups(GroupsPurpose::SetChatMemberStatus { user_id, .. })) =
            pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.groups.admin_rights.remove(&(chat_id.0, user_id));
            self.groups.members_changed(chat_id.0);
        }
        // Slice G1: `setChatMemberTag` confirmed — the custom
        // title itself arrives via `updateChatMember`; drop
        // cached member pages so the new tag is refetched
        // instead of showing stale data.
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::Groups(
                GroupsPurpose::SetChatMemberTag { .. }
            ))
        ) && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.groups.members_changed(chat_id.0);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::LeaveBeforeDelete)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.chat_list.delete_after_leave.push(chat_id);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::CloseSecretChatBeforeDelete)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.chat_list.delete_secret_after_close.push(chat_id);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::RevokeSecretChatBeforeClose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.chat_list.close_secret_after_revoke.push(chat_id);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::LeaveChat)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(chat) = self.chats.get_mut(&chat_id.0)
        {
            // Optimistic: `updateChatMember` confirms. TDLib errors
            // keep the old status (Error arm below does not touch it).
            chat.set_member_status(ChannelMemberStatus::Left, None);
            self.drop_similar_strip_if_not_member(chat_id);
            self.release_chat_history(chat_id);
        }
        // Slice G1: `deleteChat` confirmed — drop the chat locally.
        // The schema (1.8.67, line 11850) deletes the chat for all
        // members and releases the username; no update announces
        // it, so the client removes it itself.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::DeleteChat)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.chats.remove(&chat_id.0);
            self.groups.similar_strips.remove(&chat_id.0);
            self.forget_chat_history(chat_id);
            self.groups
                .supergroup_members
                .retain(|(id, _), _| *id != chat_id.0);
            self.groups.admin_lists.remove(&chat_id.0);
            self.groups.member_actions.remove(&chat_id.0);
        }
        // Phase D3a: `processChatJoinRequest` confirmed — drop the
        // processed request from the cached list. The count is
        // approximate per the schema; `updateChatPendingJoinRequests`
        // is the authoritative badge source.
        // An approved request adds a member: the member lists ask again.
        // The request leaves the chat-wide list and one link's list.
        if let Some(RequestPurpose::Groups(GroupsPurpose::ProcessChatJoinRequest { user_id })) =
            pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.groups.members_changed(chat_id.0);
            self.forget_join_request(chat_id, user_id);
        }
        // B8: bulk join-request processing and revoked-link deletion.
        match pending.map(|p| (p.purpose, p.id, p.chat_id)) {
            Some((
                RequestPurpose::Groups(GroupsPurpose::ProcessLinkJoinRequests { .. }),
                _,
                Some(chat_id),
            )) => {
                // Only the list of the link that was processed empties;
                // another link opened meanwhile keeps its rows and page.
                // That link's page asked before this went out would bring
                // handled requests back, so it is dropped.
                let link = pending.and_then(|p| p.invite_link());
                if let Some(state) = self.groups.invite_pages.join_requests_mut(chat_id.0)
                    && link == Some(state.invite_link.as_str())
                {
                    if let PageStage::Loading(page) =
                        std::mem::replace(&mut state.stage, PageStage::Ready)
                    {
                        self.requests.take(page);
                        state.stage = PageStage::Ready;
                    }
                    state.requests.clear();
                    state.total_count = 0;
                }
                // The requests list and badge may now be stale; refetch.
                self.drop_chat_join_request_pages(chat_id);
                self.groups.join_requests.remove(&chat_id.0);
            }
            Some((
                RequestPurpose::Groups(GroupsPurpose::ProcessAllChatJoinRequests { .. }),
                _,
                Some(chat_id),
            )) => {
                self.drop_chat_join_request_pages(chat_id);
                self.groups.join_requests.insert(
                    chat_id.0,
                    JoinRequestFetch::Loaded(JoinRequestList {
                        total_count: 0,
                        requests: Vec::new(),
                        query: String::new(),
                        more: None,
                    }),
                );
                self.groups.pending_join_request_counts.insert(chat_id.0, 0);
                self.groups.pending_join_request_users.remove(&chat_id.0);
            }
            Some((RequestPurpose::DeleteRevokedChatInviteLink, id, Some(chat_id))) => {
                if let Some((_, link)) = self.groups.revoked_link_deletions.remove(&id)
                    && let Some(InviteLinkFetch::Loaded(list)) =
                        self.groups.revoked_invite_links.get_mut(&chat_id.0)
                {
                    let before = list.links.len();
                    list.links.retain(|e| e.invite_link != link);
                    if list.links.len() < before {
                        list.total_count = list.total_count.saturating_sub(1);
                    }
                }
            }
            Some((RequestPurpose::DeleteAllRevokedChatInviteLinks, _, Some(chat_id)))
                if pending.and_then(|p| p.user_id()).is_some() =>
            {
                // Another admin's revoked links were deleted.
                if let Some(state) = self.groups.invite_pages.admin_links_mut(chat_id.0) {
                    state.revoked = InviteLinkFetch::Loaded(InviteLinkList {
                        total_count: 0,
                        links: Vec::new(),
                    });
                }
                self.groups.invite_link_counts.remove(&chat_id.0);
            }
            Some((RequestPurpose::DeleteAllRevokedChatInviteLinks, _, Some(chat_id))) => {
                // Only a list that is shown empties; a closed one stays closed.
                if let Some(slot) = self.groups.revoked_invite_links.get_mut(&chat_id.0) {
                    *slot = InviteLinkFetch::Loaded(InviteLinkList {
                        total_count: 0,
                        links: Vec::new(),
                    });
                }
            }
            _ => {}
        }
        // B10: the own profile photos changed — refetch the gallery.
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::SetProfilePhoto | RequestPurpose::DeleteProfilePhoto)
        ) && let Some(me) = self.my_user_id
        {
            self.forget_user_photos(me);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::AddContact) {
            // Phase 6: the new contact arrives via `updateUser`
            // (`is_contact` flips); invalidate the list so the
            // contacts tab refetches it.
            self.users_state.contacts.outdate();
        }
        // Slice A6: a contacts mutation landed — never optimistic:
        // the new list arrives via the `getContacts` refetch the
        // tab triggers.
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::RemoveContact) => {
                self.users_state.contacts.outdate();
                // The delete-synced-contacts batch remove shares
                // this purpose but carries no user_id — its notice
                // must not read as a single delete (or overwrite
                // the synced flow's own notice on arrival order).
                self.users_state.contacts_notice =
                    Some(if pending.and_then(|p| p.user_id()).is_some() {
                        "Contact deleted.".to_string()
                    } else {
                        "Synced contacts deleted from the servers.".to_string()
                    });
                // Slice A6: the server confirmed the deletion —
                // drop the contact flag on the cached user too so
                // the info panel stops offering "Delete contact"
                // before the refetched list arrives.
                if let Some(user_id) = pending.and_then(|p| p.user_id())
                    && let Some(user) = self.users.get_mut(&user_id)
                {
                    user.is_contact = false;
                }
            }
            Some(RequestPurpose::BlockSenderFromReplies) => {
                use crate::message_menu_origin::RepliesBlockStage::Submitting;
                let asked = pending.map(|p| p.id);
                let box_is_for_it = self
                    .users_state
                    .replies_block
                    .as_ref()
                    .is_some_and(|b| Some(b.stage) == asked.map(Submitting));
                if box_is_for_it && let Some(block) = self.users_state.replies_block.take() {
                    self.users_state.replies_blocked.push(block.name);
                }
            }
            Some(RequestPurpose::ImportContacts) => {
                self.users_state.contacts.outdate();
                self.users_state.contacts_notice = Some("Contacts imported.".to_string());
            }
            Some(RequestPurpose::ClearImportedContacts) => {
                self.users_state.contacts.outdate();
                self.users_state.contacts_notice =
                    Some("Synced contacts deleted from the servers.".to_string());
            }
            _ => {}
        }
        // Slice A6: a user-scoped `setMessageSenderBlockList`
        // succeeded — the `ok` carries no state, but the request
        // we just confirmed does, so the cached
        // `UserFullInfoData.blocked` is updated authoritatively
        // (never flipped optimistically). Chat-scoped (CL3)
        // requests carry no user_id and keep flowing through
        // `updateChatBlockList`.
        if let Some(p) = pending
            && let RequestPurpose::Users(UsersPurpose::SetMessageSenderBlockList { block }) =
                p.purpose
            && let Some(user_id) = p.user_id()
            && let Some(info) = self.users_state.user_full_infos.get_mut(&user_id)
        {
            info.blocked = block;
        }
        if pending.is_some_and(|p| is_auth_submit(p.purpose)) {
            self.auth_state.last_auth_error = None;
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::RequestAuthenticationPasswordRecovery)
        ) && extra.is_some_and(|extra| {
            self.auth_state.password_recovery == PasswordRecovery::Requested(extra)
        }) {
            self.auth_state.password_recovery = PasswordRecovery::CodeSent;
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::CheckAuthenticationPasswordRecoveryCode)
        ) && extra.is_some_and(|extra| {
            self.auth_state.password_recovery == PasswordRecovery::CheckingCode(extra)
        }) {
            self.auth_state.password_recovery = PasswordRecovery::CodeVerified;
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::IsLoginEmailAddressRequired)
        ) && extra.is_some_and(|extra| {
            self.auth_state.login_email_requirement == LoginEmailRequirement::Checking(extra)
        }) {
            self.auth_state.login_email_requirement = LoginEmailRequirement::Required;
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::CheckOauthRequestMatchCode)
        ) && let Some(id) = extra
        {
            self.auth_state.oauth.match_code_ok(id);
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::DeclineOauthRequest)
        ) && let Some(id) = extra
        {
            self.auth_state.oauth.decline_ok(id);
        }
        if let Some(RequestPurpose::Settings(SettingsPurpose::ClearAllDraftMessages {
            exclude_secret_chats,
        })) = pending.map(|p| p.purpose)
        {
            let id = pending.map(|p| p.id);
            if matches!(
                self.settings.clear_drafts,
                ClearDraftsStage::Clearing { request } if Some(request) == id
            ) {
                self.settings.clear_drafts = ClearDraftsStage::Idle;
            }
            self.clear_all_local_drafts(exclude_secret_chats);
            self.messages
                .message_action_note
                .push(crate::lang::tr(crate::lang::keys::Q_OPS_DRAFTS_CLEARED).to_string());
        }
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::Media(MediaPurpose::ToggleAllDownloadsArePaused {
                are_paused,
            })) => {
                self.media
                    .downloads
                    .set_all_user_paused(&self.media.files, are_paused);
            }
            Some(RequestPurpose::Media(MediaPurpose::RemoveAllFilesFromDownloads { scope })) => {
                for id in self.media.downloads.clear_listed(scope) {
                    if !self.media.downloads.is_listed(id) {
                        self.sync.download_names.remove(&id);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Session {
    /// A `setChatPermissions` the server accepted: saves still out for the
    /// chat now roll back to its values, not to the ones from before it.
    fn settle_permissions_save(&mut self, pending: Option<&PendingRequest>) {
        let Some(pending) = pending else {
            return;
        };
        let (Some(RequestRollback::ChatPermissions { sent, .. }), Some(chat_id)) =
            (&pending.rollback, pending.chat_id)
        else {
            return;
        };
        let sent = *sent;
        self.requests.rebase_permission_rollbacks(chat_id, sent);
    }
}
