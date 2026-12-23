//! TDLib updates and answers for groups and channels: members, admin rights, invite links, join requests, boosts, communities.
mod parse;

use crate::ids::ChatId;
use crate::telegram::envelope::*;
pub(crate) use parse::parse_groups_payload;

/// Payloads for groups and channels: members, admin rights, invite links, join requests, boosts, communities; wrapped as
/// [`EnvelopePayload::Groups`].
#[derive(Debug, Clone, PartialEq)]
pub enum GroupsPayload {
    /// `updateSupergroup` — `supergroup.is_forum` is how Quill learns a
    /// supergroup is a forum (`chatTypeSupergroup` has no forum flag).
    /// Parity slice: the first active username (`supergroup.usernames`,
    /// schema 1.8.67 lines 2746/2372) feeds the channel/supergroup header.
    /// `updateBasicGroup` — only `basicGroup.member_count` is kept (the
    /// header's "N members").
    UpdateBasicGroup {
        basic_group_id: i64,
        member_count: i32,
        /// Own `basicGroup.status` (schema 1.8.67, line 2714); `Unknown`
        /// when missing. Gates member moderation and ownership transfer.
        /// Own status with its rights block (`supergroup.status`).
        status: MemberStatus,
        /// B7: `basicGroup.is_active` - false once upgraded to a
        /// supergroup.
        is_active: bool,
    },
    UpdateSupergroup {
        supergroup_id: i64,
        /// `supergroup.verification_status` (schema line 2746): the chat
        /// row's verified check / SCAM / FAKE label.
        verification: crate::peer_badge::VerificationStatus,
        is_forum: bool,
        /// Subsection tabs: `supergroup.has_forum_tabs` (schema 1.8.67,
        /// line 2746) — a forum whose topics show as tabs, the way
        /// Telegram Desktop shows them (`ChannelData::useSubsectionTabs`).
        has_forum_tabs: bool,
        /// `supergroup.has_forum_sidebar` (schema 1.8.70): topics shown in a
        /// sidebar. Telegram Desktop has no sidebar layout yet; Quill only
        /// keeps the flag so toggling topics doesn't clear it.
        has_forum_sidebar: bool,
        /// `supergroup.has_automatic_translation` (schema 1.8.67, line
        /// 2746): the channel shows its messages translated for everyone.
        has_automatic_translation: bool,
        username: String,
        /// `supergroup.usernames`: active/disabled/collectible lists.
        usernames: SupergroupUsernames,
        /// `supergroup.member_count` — may be 0 until full info is known.
        member_count: i32,
        /// `supergroup.boost_level` ("approximate boost level"): when it
        /// moves, the cached boost status is out of date.
        boost_level: i32,
        /// Phase A1: own `chatMemberStatus*` (`supergroup.status`, schema
        /// 1.8.67 line 2746 — "Current user status in the supergroup or
        /// channel"), with the administrator's rights block. Drives
        /// slow-mode bypass (admins/creators are exempt).
        status: MemberStatus,
        /// Slice G1: `supergroup.join_by_request` (schema 1.8.67, lines
        /// 2733/2746) — drives the "Approve new members" toggle.
        join_by_request: bool,
        /// Slice G1: `supergroup.is_broadcast_group` (schema 1.8.67,
        /// lines 2736/2746) — drives the broadcast-group toggle.
        is_broadcast_group: bool,
        /// Slice G2: `supergroup.sign_messages` (schema 1.8.67, line 2746)
        /// — channel author signatures.
        sign_messages: bool,
        /// Slice G2: `supergroup.show_message_sender` (schema 1.8.67, line
        /// 2746) — sender shown alongside the signature; only meaningful
        /// when `sign_messages` is true.
        show_message_sender: bool,
        /// B7: `supergroup.join_to_send_messages` (schema 1.8.67, line
        /// 2746) — discussion group members must join to write.
        join_to_send_messages: bool,
        /// `supergroup.is_hidden_from_chat_lists` (TDLib 1.8.72): the
        /// channel was joined only for the Newsfeed.
        is_hidden_from_chat_lists: bool,
        /// `supergroup.paid_message_star_count`: Stars non-administrators
        /// pay per message (a channel's direct messages group).
        paid_message_star_count: i64,
        /// `supergroup.restriction_info.restriction_reason` is not empty
        /// (schema 1.8.68 `restrictionInfo`): the content must be
        /// restricted.
        restricted: bool,
        /// `supergroup.is_direct_messages_group` /
        /// `is_administered_direct_messages_group`: the viewer's side in a
        /// channel's direct messages (suggested posts).
        direct_messages: Option<crate::suggested_posts::DirectMessagesRole>,
    },
    /// `supergroup` — `getSupergroup` response. Phase A1: also keeps own
    /// `status` (`supergroup.status`, schema 1.8.67 line 2746) for the
    /// slow-mode bypass check.
    Supergroup {
        supergroup_id: i64,
        is_forum: bool,
        /// Subsection tabs: `supergroup.has_forum_tabs` (schema 1.8.67,
        /// line 2746).
        has_forum_tabs: bool,
        /// `supergroup.has_forum_sidebar` (schema 1.8.70): topics shown in a
        /// sidebar. Telegram Desktop has no sidebar layout yet; Quill only
        /// keeps the flag so toggling topics doesn't clear it.
        has_forum_sidebar: bool,
        /// `supergroup.has_automatic_translation` (schema 1.8.67, line
        /// 2746): the channel shows its messages translated for everyone.
        has_automatic_translation: bool,
        username: String,
        /// Own status with its rights block (`supergroup.status`).
        status: MemberStatus,
        /// Slice G1: `supergroup.join_by_request` (schema 1.8.67, lines
        /// 2733/2746) — drives the "Approve new members" toggle.
        join_by_request: bool,
        /// Slice G1: `supergroup.is_broadcast_group` (schema 1.8.67,
        /// lines 2736/2746) — drives the broadcast-group toggle.
        is_broadcast_group: bool,
        /// Slice G2: `supergroup.sign_messages` (schema 1.8.67, line 2746).
        sign_messages: bool,
        /// Slice G2: `supergroup.show_message_sender` (schema 1.8.67, line
        /// 2746).
        show_message_sender: bool,
        /// B7: `supergroup.join_to_send_messages` (schema 1.8.67, line
        /// 2746).
        join_to_send_messages: bool,
        /// `supergroup.is_hidden_from_chat_lists` (TDLib 1.8.72).
        is_hidden_from_chat_lists: bool,
        /// `supergroup.paid_message_star_count`.
        paid_message_star_count: i64,
        /// The viewer's side in a channel's direct messages.
        direct_messages: Option<crate::suggested_posts::DirectMessagesRole>,
    },
    /// `chatMember` — `getChatMember` response for a channel.
    ChatMember { member: ParsedChatMember },
    /// `updateChatMember` — own or peer membership changed; only the
    /// `new_chat_member` is kept.
    UpdateChatMember {
        chat_id: ChatId,
        member: ParsedChatMember,
    },
    /// `supergroupFullInfo` — `getSupergroupFullInfo` response (schema
    /// 1.8.67, line 11513). The response carries no supergroup id; it is
    /// resolved from the pending request in `Session::apply`. Kept:
    /// `description`, `member_count`, `linked_chat_id` (schema 1.8.67,
    /// line 2792; the discussion-group chat id for the channel header's
    /// "Discuss" affordance), plus the slow-mode fields and boost counts
    /// (Phase A1: `slow_mode_delay` / `slow_mode_delay_expires_in`, schema
    /// 1.8.67 lines 2758–2759; `my_boost_count` / `unrestrict_boost_count`,
    /// lines 2779–2780) that drive composer slow-mode enforcement, plus
    /// Phase D2's `can_get_statistics` (line 2792) gating the statistics
    /// entry point. Slice S11: `can_set_sticker_set` (line 2765),
    /// `sticker_set_id` / `custom_emoji_sticker_set_id` (line 2792) for
    /// group sticker-set management. Dropped: admin/restricted/banned
    /// counts, invite link, gift fields, paid-message and other statistics
    /// flags, location.
    SupergroupFullInfo {
        /// `photo`: the current photo, the first one of the photo viewer.
        photo: Option<ParsedProfilePhoto>,
        description: String,
        member_count: i32,
        linked_chat_id: i64,
        /// `direct_messages_chat_id`: the channel's direct messages group (or
        /// the channel, for that group); 0 when none.
        direct_messages_chat_id: i64,
        slow_mode_delay: i32,
        slow_mode_delay_expires_in: f64,
        my_boost_count: i32,
        unrestrict_boost_count: i32,
        /// Phase D2: `supergroupFullInfo.can_get_statistics` (schema 1.8.67,
        /// line 2792) — true when chat statistics are available via
        /// `getChatStatistics`. Gates the statistics entry point.
        can_get_statistics: bool,
        /// Slice G2: `supergroupFullInfo.has_aggressive_anti_spam_enabled`
        /// (schema 1.8.67, line 2792).
        has_aggressive_anti_spam_enabled: bool,
        /// Slice G2: `supergroupFullInfo.can_toggle_aggressive_anti_spam`
        /// (schema 1.8.67, line 2792) — gates the anti-spam toggle.
        can_toggle_aggressive_anti_spam: bool,
        /// Slice S11: `supergroupFullInfo.can_set_sticker_set` (schema
        /// 1.8.67, line 2765) — true when the supergroup sticker set can
        /// be changed; gates the group sticker-set affordance.
        can_set_sticker_set: bool,
        /// Slice S11: `supergroupFullInfo.sticker_set_id` (schema 1.8.67,
        /// line 2792) — the installed group sticker set; 0 when none.
        sticker_set_id: i64,
        /// Slice S11: `supergroupFullInfo.custom_emoji_sticker_set_id`
        /// (schema 1.8.67, line 2792) — the group's custom-emoji set; 0
        /// when none.
        custom_emoji_sticker_set_id: i64,
        /// B7: admin-toggle flags of `supergroupFullInfo`.
        admin: SupergroupFullAdmin,
        /// `bot_commands`: the commands of the bots in the group.
        bot_commands: Vec<GroupBotCommands>,
        /// `share_theme`: the QR box's saved theme.
        share_theme: crate::peer_qr::theme::ShareTheme,
        /// `restricted_count` / `banned_count`: the permissions box's
        /// Exceptions and Removed users rows.
        member_counts: SupergroupMemberCounts,
        /// `location` / `can_send_gift`: the profile's location row and
        /// Gift button.
        profile: SupergroupProfileFacts,
    },
    /// Slice (communities backend core): `updateCommunity` (schema 1.8.67,
    /// line 10726) — the update carries the full `community` object and is
    /// guaranteed to arrive before the `communityId` of a just-created
    /// community, so the reducer inserts it create-on-first-sight.
    UpdateCommunity { community: ParsedCommunity },
    /// Slice (communities backend core): `updateCommunityFullInfo`
    /// (schema 1.8.67, line 10753) — carries its own `community_id`, so
    /// it applies whenever it arrives (no pending-request correlation).
    /// TDLib sends it whenever the pack changes; the first fetch is the
    /// direct `getCommunityFullInfo` answer below.
    UpdateCommunityFullInfo {
        community_id: i64,
        full_info: ParsedCommunityFullInfo,
    },
    /// TDLib 1.8.68: `communityFullInfo` — the direct answer of
    /// `getCommunityFullInfo` (replaced 1.8.67's `loadCommunityFullInfo`,
    /// which answered `ok` and delivered the pack through
    /// `updateCommunityFullInfo`). Carries no community id; the reducer
    /// correlates it through `PendingRequest::community_id`.
    CommunityFullInfo { full_info: ParsedCommunityFullInfo },
    /// Slice (communities backend core): `communityId` (schema 1.8.67,
    /// line 2264) — the response of `createCommunity` (line 11806). The
    /// driver chains it into `getCommunityFullInfo`.
    CommunityId { id: i64 },
    /// Slice G2: `updateChatWelcomeMessages` (schema 1.8.67, line 10649)
    /// — the chat's welcome-message pack, sent after
    /// `loadChatWelcomeMessages` and whenever the pack changes.
    UpdateChatWelcomeMessages {
        chat_id: i64,
        messages: Vec<ParsedWelcomeMessage>,
    },
    /// Slice G2: `updateChatHasWelcomeMessages` (schema 1.8.67, line
    /// 10600) — the chat's `has_welcome_messages` field changed.
    UpdateChatHasWelcomeMessages {
        chat_id: i64,
        has_welcome_messages: bool,
    },
    /// Slice G2: `chatBoostStatus` (schema 1.8.67, line 6943) — the
    /// `getChatBoostStatus` response: level, counts and the progress to
    /// the next level.
    ChatBoostStatus(ParsedBoostStatus),
    /// `chatBoostFeatures` — the `getChatBoostFeatures` answer.
    ChatBoostFeatures(ParsedBoostFeatures),
    /// `jsonValueObject`, the `getApplicationConfig` answer: only
    /// `boosts_per_sent_gift` (0 when the key is missing),
    /// `ton_blockchain_explorer_url`, `ton_usd_rate`, the affiliate
    /// switches `starref_connect_allowed` / `starref_program_allowed`, the
    /// Premium purchase keys, the Fragment keys, the passkey switches and
    /// the per-user reaction limits are kept.
    ApplicationConfig {
        boosts_per_gift: i32,
        /// `forum_upgrade_participants_min`, when the config names it.
        forum_min_members: Option<i32>,
        ton_explorer_url: Option<String>,
        ton_usd_rate: Option<f64>,
        /// `stars_usd_withdraw_rate_x1000` / 1000.
        stars_usd_rate: Option<f64>,
        starref_join: bool,
        starref_setup: bool,
        /// `settings_display_passkeys` and `passkeys_account_passkeys_max`
        /// (`crate::passkeys`).
        passkeys: crate::passkeys::PasskeysConfig,
        premium_purchase: crate::premium_hub::purchase::PremiumPurchase,
        fragment: crate::premium_hub::fragment::FragmentConfig,
        reaction_limits: crate::reaction_limit::ReactionLimits,
    },
    /// Slice G2: `chatBoostSlots` (schema 1.8.67, line 6968) — the
    /// `getAvailableChatBoostSlots` / `boostChat` response.
    ChatBoostSlots { slots: Vec<ParsedBoostSlot> },
    /// Phase D2: `chatStatisticsChannel` / `chatStatisticsSupergroup` —
    /// `getChatStatistics` response (schema 1.8.67, line 15760). The
    /// response carries no chat id; it is resolved from the pending
    /// request in `Session::apply`.
    ChatStatistics { statistics: ChatStatistics },
    /// `messageStatistics` — the `getMessageStatistics` answer (no ids;
    /// correlated through the pending request).
    MessageStatistics { statistics: MessageStatisticsView },
    /// A bare `StatisticalGraph` — the `getStatisticalGraph` answer for
    /// an async or zoomed graph.
    StatisticalGraph { graph: StatisticalGraph },
    /// Phase D3a: `chatInviteLink` response (TDLib 1.8.67, line 2627) —
    /// the created/edited link from `createChatInviteLink` /
    /// `editChatInviteLink`. Correlated to the chat by the request's
    /// `PendingRequest::chat_id`.
    ChatInviteLink { link: ParsedChatInviteLink },
    /// `checkChatInviteLink` answer (schema 1.8.67, line 2684).
    ChatInviteLinkInfo {
        title: String,
        member_count: i32,
        creates_join_request: bool,
        is_channel: bool,
    },
    /// Phase D3a: `chatInviteLinks` (TDLib 1.8.67, line 2630) — the
    /// response of `getChatInviteLinks` / `revokeChatInviteLink`.
    /// Correlated to the chat by the request's `PendingRequest::chat_id`.
    ChatInviteLinks {
        total_count: i32,
        links: Vec<ParsedChatInviteLink>,
    },
    /// Phase D3a: `chatJoinRequests` (TDLib 1.8.67, line 2691) — the
    /// response of `getChatJoinRequests`. Correlated to the chat by the
    /// request's `PendingRequest::chat_id`.
    ChatJoinRequests {
        total_count: i32,
        requests: Vec<ParsedChatJoinRequest>,
    },
    /// `foundChatBoosts` — the `getChatBoosts` answer.
    FoundChatBoosts {
        total_count: i32,
        boosts: Vec<ParsedChatBoost>,
        next_offset: String,
    },
    /// `chatBoostLink` — the `getChatBoostLink` answer.
    ChatBoostLink { link: String, is_public: bool },
    /// B8: `chatInviteLinkCounts` — the `getChatInviteLinkCounts` answer.
    ChatInviteLinkCounts {
        counts: Vec<ParsedChatInviteLinkCount>,
    },
    /// B8: `chatInviteLinkMembers` — the `getChatInviteLinkMembers` answer.
    ChatInviteLinkMembers {
        total_count: i32,
        members: Vec<ParsedChatInviteLinkMember>,
    },
    /// Phase D3b: `chatAdministrators` (TDLib 1.8.67, line 2485) — the
    /// response of `getChatAdministrators` (line 13632). Carries no chat
    /// id; correlated to the chat by the request's
    /// `PendingRequest::chat_id`.
    ChatAdministrators {
        administrators: Vec<ChatAdministratorEntry>,
    },
    /// Slice G1: `createdBasicGroupChat` (TDLib 1.8.67, line 3644) — the
    /// response of `createNewBasicGroupChat` (line 13327):
    /// `createdBasicGroupChat chat_id:int53
    /// failed_to_add_members:failedToAddMembers = CreatedBasicGroupChat;`
    /// The new chat itself arrives as `updateNewChat`.
    CreatedBasicGroupChat { chat_id: i64 },
    /// Slice G1: `failedToAddMembers` (TDLib 1.8.67, line 3640) — the
    /// response of `addChatMembers` (line 13584):
    /// `failedToAddMembers
    /// failed_to_add_members:vector<failedToAddMember> =
    /// FailedToAddMembers;`
    /// Only the failure count is kept; per-user errors are dropped.
    FailedToAddMembers { failed_count: i32 },
    /// Slice G1: `basicGroupFullInfo` (TDLib 1.8.67, line 2714) — the
    /// response of `getBasicGroupFullInfo` (line 11507):
    /// `basicGroupFullInfo photo:chatPhoto description:string
    /// creator_user_id:int53 members:vector<chatMember> ... =
    /// BasicGroupFullInfo;`
    /// The member list (the basic-group member dialog) and the
    /// description (info panel, Edit box) are kept; correlated to the chat
    /// by the request's `PendingRequest::chat_id`. `bot_commands` feeds the
    /// composer's `/` menu in groups.
    BasicGroupFullInfo {
        description: String,
        members: Vec<ParsedChatMember>,
        bot_commands: Vec<GroupBotCommands>,
        /// `photo`: the group's current photo, the first one of its photo
        /// viewer.
        photo: Option<ParsedProfilePhoto>,
    },
    /// Phase D3c: `chatEvents` (TDLib 1.8.67, line 7938) — the response
    /// of `getChatEventLog` (line 15252). Carries no chat id; correlated
    /// to the chat by the request's `PendingRequest::chat_id`. Events
    /// arrive in reverse chronological order (decreasing event `id`).
    ChatEvents { events: Vec<ParsedChatEvent> },
    /// Phase D3b: `chatMembers` (TDLib 1.8.67, line 2529) — the response
    /// of `getSupergroupMembers` (line 15238). Drives the promote flow's
    /// member picker. Carries no supergroup id; correlated by the
    /// request's `PendingRequest::chat_id`.
    SupergroupMembers {
        members: Vec<ParsedChatMember>,
        total_count: i32,
    },
    /// Phase D3a: `updateNewChatJoinRequest` (TDLib 1.8.67, line 11210) —
    /// a user requested to join the chat. Carries its own `chat_id`.
    UpdateNewChatJoinRequest {
        chat_id: i64,
        request: ParsedChatJoinRequest,
        user_chat_id: i64,
        invite_link: ParsedChatInviteLink,
        query_id: i64,
    },
    /// Phase D3a: `updateChatPendingJoinRequests` (TDLib 1.8.67, line
    /// 10555) — the pending-join-request summary changed. Carries its own
    /// `chat_id`; the full request list still needs `getChatJoinRequests`.
    UpdateChatPendingJoinRequests {
        chat_id: i64,
        total_count: i32,
        user_ids: Vec<i64>,
    },
    /// Parity slice: `updateSupergroupFullInfo` (schema 1.8.67, line 10750)
    /// — the update carries its own `supergroup_id`, so it applies
    /// whenever it arrives (no pending-request correlation). Phase A1:
    /// also carries the slow-mode fields (schema lines 2758–2759) and
    /// boost counts (lines 2779–2780); note the schema warns no update
    /// fires when only `slow_mode_delay_expires_in` changes while both
    /// old and new values are non-zero, so the reducer timestamps every
    /// arrival and the gate decays locally.
    UpdateSupergroupFullInfo {
        supergroup_id: i64,
        description: String,
        member_count: i32,
        linked_chat_id: i64,
        /// `direct_messages_chat_id`: the channel's direct messages group (or
        /// the channel, for that group); 0 when none.
        direct_messages_chat_id: i64,
        slow_mode_delay: i32,
        slow_mode_delay_expires_in: f64,
        my_boost_count: i32,
        unrestrict_boost_count: i32,
        /// Phase D2: `supergroupFullInfo.can_get_statistics` (schema 1.8.67,
        /// line 2792).
        can_get_statistics: bool,
        /// Slice G2: `supergroupFullInfo.has_aggressive_anti_spam_enabled`
        /// (schema 1.8.67, line 2792).
        has_aggressive_anti_spam_enabled: bool,
        /// Slice G2: `supergroupFullInfo.can_toggle_aggressive_anti_spam`
        /// (schema 1.8.67, line 2792) — gates the anti-spam toggle.
        can_toggle_aggressive_anti_spam: bool,
        /// Slice S11: sticker-set fields (schema 1.8.67, lines 2765 and
        /// 2792), nested like the other fields.
        can_set_sticker_set: bool,
        sticker_set_id: i64,
        custom_emoji_sticker_set_id: i64,
        /// B7: admin-toggle flags of `supergroupFullInfo`.
        admin: SupergroupFullAdmin,
        /// `bot_commands`: the commands of the bots in the group.
        bot_commands: Vec<GroupBotCommands>,
        /// `share_theme`: the QR box's saved theme.
        share_theme: crate::peer_qr::theme::ShareTheme,
        /// `restricted_count` / `banned_count`: the permissions box's
        /// Exceptions and Removed users rows.
        member_counts: SupergroupMemberCounts,
        /// `location` / `can_send_gift`: the profile's location row and
        /// Gift button.
        profile: SupergroupProfileFacts,
    },
    /// `updateBasicGroupFullInfo` (schema 1.8.67): the description and the
    /// commands of the group's bots are kept.
    UpdateBasicGroupFullInfo {
        basic_group_id: i64,
        description: String,
        bot_commands: Vec<GroupBotCommands>,
    },
    /// `ChatJoinResult` — `joinChat` response.
    JoinChatResult(ChatJoinResult),
    /// `canTransferOwnership` answer (TDLib 1.8.67, `schema/td_api.tl:8568`);
    /// honored only for the pending `CanTransferOwnership` purpose.
    CanTransferOwnershipResult { result: CanTransferOwnershipResult },
}
