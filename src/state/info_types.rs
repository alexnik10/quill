//! Full-info caches, fetch cursors and contact rows.
use super::*;

/// Phase 6: cached `userFullInfo` subset (schema 1.8.67, line 2468) — the
/// bio and the preferred profile-photo file from `photo:chatPhoto`
/// (parsed in `EnvelopePayload::UserFullInfo`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserFullInfoData {
    pub bio: String,
    /// File id of the preferred `chatPhoto` size (`None` = no photo).
    /// The `ParsedFile` is cached in `Session::files` by the apply arm.
    pub photo_file_id: Option<i32>,
    /// A5: `chatPhoto.id` (schema 1.8.67, line 1030) — the
    /// `profile_photo_id` for `deleteProfilePhoto`.
    pub photo_id: Option<i64>,
    /// Slice A6: `userFullInfo.block_list` is `blockListMain` — drives
    /// the Block/Unblock label in the user info panel.
    pub blocked: bool,
    /// Birthday and groups in common (`userFullInfo`).
    pub extras: crate::telegram::envelope::UserProfileExtras,
    /// The Stars rating (`rating`, `pending_rating`).
    pub ratings: crate::stars_rating::UserRatings,
    /// `has_restricted_voice_and_video_note_messages`: the user accepts no
    /// voice or video messages (tdesktop `VoiceMessagesForbidden`).
    pub voice_notes_restricted: bool,
}

/// B10: which chat-id list a profile panel fetched. The key of
/// `Session::profile_chat_lists` is `(kind, id)`: the user id for groups
/// in common, the channel chat id for similar channels, 0 for the
/// current user's suitable personal channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileChatsKind {
    GroupsInCommon,
    SimilarChats,
    SuitablePersonalChats,
    /// B7: the groups that can become a channel's discussion group
    /// (`getSuitableDiscussionChats`); key id 0.
    SuitableDiscussionChats,
    /// The owned supergroups and channels that can join a community
    /// (`getSuitableCommunityChats`, TDLib 1.8.70); key id 0.
    SuitableCommunityChats,
}

/// Groups in common load a page at a time (`getGroupsInCommon` takes the
/// last chat id of the previous page as `offset_chat_id`).
pub const GROUPS_IN_COMMON_PAGE: usize = 40;
/// The list gets a search field once it holds more than this many groups.
pub const GROUPS_IN_COMMON_SEARCH_MIN: usize = 20;

/// The next page of a loaded profile chat list (groups in common are the
/// only list that pages; the others are `Exhausted` from the start).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MorePage {
    /// More may exist and none is asked for.
    #[default]
    Idle,
    /// This request asks for the next page; only its answer (or failure)
    /// touches the list.
    Loading(RequestId),
    /// The last page came back short, or a follow-up failed: nothing more
    /// to load.
    Exhausted,
}

impl MorePage {
    pub fn loading(self) -> bool {
        matches!(self, Self::Loading(_))
    }
}

/// B10: fetch state of one `ProfileChatsKind` list. `Loading` names the
/// request it waits for, so an answer or failure of an older request (the
/// panel was reopened meanwhile) never lands; `Failed` keeps the reason
/// for a Retry row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileChatsFetch {
    Loading(RequestId),
    Loaded { ids: Vec<i64>, more: MorePage },
    Failed(String),
}

impl ProfileChatsFetch {
    /// A list that holds all of `ids` and has no further page.
    pub fn complete(ids: Vec<i64>) -> Self {
        Self::Loaded {
            ids,
            more: MorePage::Exhausted,
        }
    }
}

/// B10: one profile photo in the gallery (`chatPhoto`). Both files are
/// cached in `Session::files`; the thumb is the grid size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePhoto {
    pub id: i64,
    pub added_date: i32,
    pub thumb_file_id: i32,
    pub full_file_id: i32,
    pub width: i32,
    pub height: i32,
    /// A video photo's clip (cached in `Session::files` too).
    pub animation: Option<crate::telegram::envelope::ChatPhotoAnimation>,
}

impl ProfilePhoto {
    /// The gallery entry of a parsed `chatPhoto` (its files are cached
    /// separately).
    pub fn from_parsed(photo: &crate::telegram::envelope::ParsedProfilePhoto) -> Self {
        Self {
            id: photo.id,
            added_date: photo.added_date,
            thumb_file_id: photo.thumb_file_id.0,
            full_file_id: photo.full_file_id.0,
            width: photo.width,
            height: photo.height,
            animation: photo.animation,
        }
    }
}

/// The next page of a loaded photo list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PhotoPage {
    /// No page is out.
    #[default]
    Idle,
    /// This request asks for the next page; only its answer extends the list.
    Asking(RequestId),
    /// The page failed. Nothing asks again on its own; the viewer retries
    /// on the person's next step ([`PhotoPage::retry`]).
    Failed(String),
}

impl PhotoPage {
    pub fn asking(&self) -> bool {
        matches!(self, PhotoPage::Asking(_))
    }

    /// Whether the viewer may ask for the next page on its own.
    pub fn askable(&self) -> bool {
        matches!(self, PhotoPage::Idle)
    }

    /// `request` is the page this list waits for.
    pub fn answers(&self, request: RequestId) -> bool {
        *self == PhotoPage::Asking(request)
    }

    /// An explicit action (a step in the viewer) lets a failed page be asked
    /// again.
    pub fn retry(&mut self) {
        if matches!(self, PhotoPage::Failed(_)) {
            *self = PhotoPage::Idle;
        }
    }
}

/// B10: fetch state of a user's profile photos (`getUserProfilePhotos`).
/// `photos` grows a page at a time; `total_count` is the server's count.
/// Each stage names the request it waits for, so an answer to a fetch that
/// was dropped (the user's photo changed meanwhile) never lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfilePhotosFetch {
    /// The first page is out as this request.
    Loading(RequestId),
    Loaded {
        total_count: i32,
        photos: Vec<ProfilePhoto>,
        /// The next page (`offset` = `photos.len()`).
        next_page: PhotoPage,
    },
    Failed(String),
}

/// Whose photos the profile photo viewer pages over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhotoOwner {
    User(i64),
    /// A basic group, supergroup or channel.
    Chat(ChatId),
}

/// One `messageChatChangePhoto` of a group or channel (the history
/// tdesktop pages with `SharedMediaType::ChatPhoto`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPhotoChange {
    pub message_id: MessageId,
    pub photo: ProfilePhoto,
    pub is_outgoing: bool,
}

/// Fetch state of a chat's photo history (`searchChatMessages` with
/// `searchMessagesFilterChatPhoto`), newest first.
/// Like [`ProfilePhotosFetch`], each stage names the request it waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatPhotosFetch {
    /// The first page is out as this request.
    Loading(RequestId),
    Loaded {
        total_count: i32,
        changes: Vec<ChatPhotoChange>,
        /// `foundChatMessages.next_from_message_id`; 0 when nothing is left.
        next_from_message_id: MessageId,
        next_page: PhotoPage,
    },
    Failed(String),
}

/// What a photo of a [`PhotoGallery`] is to its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryPhotoKind {
    /// The photo the owner shows now.
    Main,
    /// The photo the current user set for a contact ("Photo set by you").
    Personal,
    /// A user's public photo, shown when the main one is hidden by privacy
    /// settings; listed last ("Public Photo").
    Public,
    /// An earlier photo.
    Earlier,
}

/// One photo of a profile photo gallery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryPhoto {
    pub photo: ProfilePhoto,
    pub kind: GalleryPhotoKind,
    /// Chats: the `messageChatChangePhoto` that set it, when listed.
    pub message_id: Option<MessageId>,
    pub is_outgoing: bool,
}

/// The photos the profile photo viewer pages over, newest first, as far
/// as they are loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoGallery {
    pub owner: PhotoOwner,
    pub photos: Vec<GalleryPhoto>,
    /// Every photo the owner has, loaded or not ("Photo 3 of 40").
    pub total: usize,
    /// More photos can be fetched.
    pub has_more: bool,
}

/// Phase 6: cached `supergroupFullInfo` subset (schema 1.8.67, line 2792).
#[derive(Debug, Clone, PartialEq)]
pub struct SupergroupFullInfoData {
    pub description: String,
    pub member_count: i32,
    /// Parity slice: `linked_chat_id` (schema 1.8.67, line 2792) — the
    /// discussion-group chat id for a channel; 0 when none.
    pub linked_chat_id: i64,
    /// `direct_messages_chat_id`: the channel's direct messages group, or
    /// the channel for that group; 0 when none.
    pub direct_messages_chat_id: i64,
    /// Phase A1: `slow_mode_delay` (schema 1.8.67, line 2758) — seconds
    /// between messages for non-administrator members; 0 = disabled.
    pub slow_mode_delay: i32,
    /// Phase A1: `slow_mode_delay_expires_in` (schema 1.8.67, line 2759)
    /// — seconds left at fetch time. Decays against `fetched_at_ms`: the
    /// schema warns no `updateSupergroupFullInfo` fires when only this
    /// changes while both old and new values are non-zero.
    pub slow_mode_delay_expires_in: f64,
    /// Phase A1: `my_boost_count` (schema 1.8.67, line 2779).
    pub my_boost_count: i32,
    /// Phase A1: `unrestrict_boost_count` (schema 1.8.67, line 2780) — the
    /// boosts needed to ignore slow mode; 0 if unspecified.
    pub unrestrict_boost_count: i32,
    /// Phase A1: wall-clock ms when this full info arrived (reducer
    /// stamp). `slow_mode_delay_expires_in` decays against it.
    pub fetched_at_ms: u64,
    /// Phase D2: `supergroupFullInfo.can_get_statistics` (schema 1.8.67,
    /// line 2792). Gates the channel statistics entry point in the info
    /// panel; `getChatStatistics` errors when false.
    pub can_get_statistics: bool,
    /// Slice S11: `supergroupFullInfo.can_set_sticker_set` (schema 1.8.67,
    /// line 2765) — true when the supergroup sticker set can be changed;
    /// gates the group sticker-set affordance.
    pub can_set_sticker_set: bool,
    /// Slice S11: `supergroupFullInfo.sticker_set_id` (schema 1.8.67,
    /// line 2792) — the installed group sticker set; 0 when none.
    pub sticker_set_id: i64,
    /// Slice S11: `supergroupFullInfo.custom_emoji_sticker_set_id`
    /// (schema 1.8.67, line 2792) — the group's custom-emoji set; 0
    /// when none.
    pub custom_emoji_sticker_set_id: i64,
    /// B7: the flags behind the group admin toggles (history for new
    /// members, hidden members, paid reactions).
    pub admin: crate::telegram::envelope::SupergroupFullAdmin,
    /// Links, mentions and hashtags in `description`, parsed by TDLib when
    /// the info arrives (`crate::text::about`).
    pub description_entities: Vec<crate::text::TextEntity>,
    /// Restricted and banned member counts (the permissions box rows).
    pub member_counts: crate::telegram::envelope::SupergroupMemberCounts,
    /// The profile's location row and Gift button.
    pub profile: crate::telegram::envelope::SupergroupProfileFacts,
}

impl Default for SupergroupFullInfoData {
    fn default() -> Self {
        Self {
            description: String::new(),
            member_count: 0,
            linked_chat_id: 0,
            direct_messages_chat_id: 0,
            slow_mode_delay: 0,
            slow_mode_delay_expires_in: 0.0,
            my_boost_count: 0,
            unrestrict_boost_count: 0,
            fetched_at_ms: 0,
            can_get_statistics: false,
            can_set_sticker_set: false,
            sticker_set_id: 0,
            custom_emoji_sticker_set_id: 0,
            admin: Default::default(),
            description_entities: Vec::new(),
            member_counts: Default::default(),
            profile: Default::default(),
        }
    }
}

/// Phase D2: fetch state for one chat's `getChatStatistics` result
/// (schema 1.8.67, line 15760). Keyed by chat id. `Loading` is also the
/// in-flight guard — the driver never sends a second request while one
/// is outstanding.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatStatisticsFetch {
    /// The chat's `supergroupFullInfo` (which says whether statistics can
    /// be had) has not arrived. The update that stores it moves this on
    /// (`ConnectDriver::resume_waiting_statistics`); a failed lookup ends it
    /// in `Failed`. Carries the theme the graphs were asked for.
    WaitingForInfo {
        is_dark: bool,
    },
    /// Asked for graphs in this theme, as this request: only its answer or
    /// error counts.
    Loading {
        request: RequestId,
        is_dark: bool,
    },
    /// The graphs' colors are the theme they were asked for
    /// (`ConnectDriver::refresh_chat_statistics` asks again when the
    /// theme changed).
    Loaded {
        stats: std::sync::Arc<ChatStatistics>,
        is_dark: bool,
    },
    Failed(String),
}

/// B15: fetch state for one poll's `getPollVoteStatistics` result
/// (schema 1.8.67, line 12947), keyed by (chat id, message id). `Loading`
/// is the in-flight guard.
#[derive(Debug, Clone, PartialEq)]
pub enum PollStatsFetch {
    /// Asked as this request: only its answer or error acts on the slot.
    Loading(RequestId),
    Loaded(crate::telegram::envelope::StatisticalGraph),
    Failed(String),
}

/// Phase D3a: fetch state for one chat's `getChatInviteLinks` result
/// (schema 1.8.67, line 14138). Keyed by chat id. `Loading` is the
/// in-flight guard — the driver never sends a second request while one
/// is outstanding.
#[derive(Debug, Clone, PartialEq)]
pub enum InviteLinkFetch {
    /// Nothing asked yet: the request names the viewer as the links'
    /// creator, and their id has not arrived (`updateOption my_id`).
    NeedsOwnId,
    /// Asked as this request; an admin's page takes only its own answer.
    Loading(RequestId),
    Loaded(InviteLinkList),
    Failed(String),
}

/// Phase D3a: one chat's invite-link list (`chatInviteLinks`, schema
/// 1.8.67, line 2630).
#[derive(Debug, Clone, PartialEq)]
pub struct InviteLinkList {
    pub total_count: i32,
    pub links: Vec<ParsedChatInviteLink>,
}

/// Phase D3a: fetch state for one chat's `getChatJoinRequests` result
/// (schema 1.8.67, line 14174). Same Loading-guard convention. The search
/// `query` and the id of the request the list waits for live in the stage,
/// so an answer is applied only when it is the newest one asked.
#[derive(Debug, Clone, PartialEq)]
pub enum JoinRequestFetch {
    /// A first page for `query` is in flight as `request`.
    Loading {
        query: String,
        request: RequestId,
    },
    Loaded(JoinRequestList),
    Failed(String),
}

impl JoinRequestFetch {
    /// Whether `request` is the newest one this list waits for.
    pub fn expects(&self, request: RequestId) -> bool {
        match self {
            Self::Loading { request: held, .. } => *held == request,
            Self::Loaded(list) => list.more == Some(request),
            Self::Failed(_) => false,
        }
    }

    /// The search query the list was asked with.
    pub fn query(&self) -> &str {
        match self {
            Self::Loading { query, .. } => query,
            Self::Loaded(list) => &list.query,
            Self::Failed(_) => "",
        }
    }

    /// A next-page request in flight is forgotten (its answer is dropped).
    pub fn forget_page_in_flight(&mut self) {
        if let Self::Loaded(list) = self {
            list.more = None;
        }
    }
}

/// Phase D3a: one chat's join-request list (`chatJoinRequests`, schema
/// 1.8.67, line 2691).
#[derive(Debug, Clone, PartialEq)]
pub struct JoinRequestList {
    pub total_count: i32,
    pub requests: Vec<ParsedChatJoinRequest>,
    /// The search query the list was fetched with (empty = everything).
    pub query: String,
    /// The next page, while it is in flight.
    pub more: Option<RequestId>,
}

/// B8: `getChatInviteLinkCounts` fetch state (owner only), keyed by chat.
#[derive(Debug, Clone, PartialEq)]
pub enum InviteLinkCountsFetch {
    /// In flight as this request: only its answer or error counts.
    Loading(RequestId),
    Loaded(Vec<crate::telegram::envelope::ParsedChatInviteLinkCount>),
    Failed(String),
}

/// B8: members who joined through one invite link
/// (`getChatInviteLinkMembers`, schema/td_api.tl:14540), keyed by chat.
/// Only one link's members are held per chat; `request` is the id of the
/// newest page request, so a late reply for a previously opened link is
/// ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct InviteLinkMembersState {
    pub invite_link: String,
    pub total_count: i32,
    pub members: Vec<crate::telegram::envelope::ParsedChatInviteLinkMember>,
    /// The newest page; a late reply for a previously opened link is
    /// ignored.
    pub stage: PageStage,
}

impl InviteLinkMembersState {
    pub fn loading(&self) -> bool {
        matches!(self.stage, PageStage::Loading(_))
    }

    pub fn error(&self) -> Option<&str> {
        match &self.stage {
            PageStage::Failed(error) => Some(error),
            _ => None,
        }
    }
}

/// Page size shared by join-request and link-member lists.
pub const INVITE_ADMIN_PAGE_SIZE: i32 = 50;

/// Phase D3b: fetch state for one administrator's `getChatMember` rights
/// lookup (schema 1.8.67, line 13622), keyed by (chat_id, user_id).
/// Drives the edit-rights dialog's loading / error states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminRightsFetch {
    /// Asked as this request: only its answer or error acts on the slot.
    Loading(RequestId),
    Loaded(ChatAdminRights),
    Failed(String),
}

/// Phase D3b: fetch state for one chat's `getChatAdministrators` result
/// (schema 1.8.67, line 13632). Keyed by chat id. `Loading` names the
/// request the list waits for: a refresh asks again under a new id, and
/// only that request's answer or error lands.
#[derive(Debug, Clone, PartialEq)]
pub enum AdminListFetch {
    Loading(RequestId),
    Loaded(Vec<ChatAdministratorEntry>),
    Failed(String),
    /// A membership change made the list out of date and nobody asked
    /// again yet; no request is out. Whoever shows the list (or the poll,
    /// for the one on screen) asks, which moves it to `Loading`.
    Stale,
}

/// B4: one `getPollVoters` page (schema 1.8.67, line 12941) backing the
/// poll-voters dialog. Same Loading-guard convention; a failed first page
/// lands in `Failed`, a failed "load more" keeps the loaded page.
#[derive(Debug, Clone, PartialEq)]
pub enum PollVotersFetch {
    /// The first page is out as this request; only its answer or error
    /// leaves the stage (an update of the poll makes the entry `Stale`, and
    /// the late answer is dropped with it).
    Loading(RequestId),
    /// The poll changed (`updatePoll`: counts or options moved) after this
    /// list was asked or loaded: what it held is dropped, and the dialog
    /// that shows it asks again. A send that cannot go ends in `Failed`, so
    /// nothing asks forever.
    Stale,
    Loaded {
        voters: Vec<MessageSender>,
        total_count: i32,
        more: VotersMore,
    },
    Failed(String),
}

/// The next page of a loaded voters list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VotersMore {
    /// The next page can be asked.
    Ready,
    /// The next page is out as this request; an answer to any other, or
    /// after the list was dropped, is dropped. Its error leaves the loaded
    /// page retryable.
    Asking(RequestId),
}

/// Bots slice: fetch state for the single active inline query
/// (`getInlineQueryResults`, schema 1.8.67, line 13019). Mirrors
/// `PollVotersFetch`: a failed first page lands in `Failed`, a failed
/// page-next keeps the loaded page.
#[derive(Debug, Clone, PartialEq)]
pub enum InlineQueryFetch {
    /// The first page is out under `request`; only its answer or error
    /// settles the slot.
    Loading {
        request: RequestId,
    },
    Loaded {
        inline_query_id: i64,
        button: Option<InlineQueryResultsButton>,
        results: Vec<InlineQueryResultSummary>,
        next_offset: String,
        /// The next page of these results.
        more: InlineMore,
    },
    Failed(String),
}

/// The "load more" of a loaded inline query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum InlineMore {
    #[default]
    Idle,
    /// The page at `next_offset` is out under `request`.
    Asking { request: RequestId },
    /// The page at `offset` failed: it is not asked again until the next
    /// query replaces the slot.
    Failed { offset: String },
}

impl InlineQueryFetch {
    /// A request of this fetch is out.
    pub fn in_flight(&self) -> bool {
        self.request().is_some()
    }

    /// The request this fetch waits for: the first page, or the next one.
    pub fn request(&self) -> Option<RequestId> {
        match self {
            Self::Loading { request }
            | Self::Loaded {
                more: InlineMore::Asking { request },
                ..
            } => Some(*request),
            Self::Loaded { .. } | Self::Failed(_) => None,
        }
    }
}

/// Bots slice: the single active inline-query slot — which (chat, bot)
/// the results belong to, the query text that produced them, and the
/// current fetch state.
#[derive(Debug, Clone, PartialEq)]
pub struct InlineQuerySlot {
    pub chat_id: ChatId,
    pub bot_user_id: i64,
    pub query: String,
    pub fetch: InlineQueryFetch,
}

impl InlineQuerySlot {
    /// The `next_offset` a "load more" request failed on, if it did.
    pub fn more_failed(&self) -> Option<&str> {
        match &self.fetch {
            InlineQueryFetch::Loaded {
                more: InlineMore::Failed { offset },
                ..
            } => Some(offset),
            _ => None,
        }
    }
}

impl InlineBotResolve {
    /// The username this is for.
    pub fn username(&self) -> &str {
        match self {
            Self::Resolving { username, .. }
            | Self::Resolved { username, .. }
            | Self::Failed { username, .. } => username,
        }
    }
}

/// Bots slice: `@botname` → bot user id resolution for inline mode.
/// `is_inline` is `Some` when the bot was found in the local user cache
/// (`ParsedUser.is_inline`); `None` when it came from `searchPublicChat`
/// (the chat answer carries no user object — the query attempt itself is
/// the capability check, and its error surfaces honestly). `request` is
/// the lookup the answer must come from.
#[derive(Debug, Clone, PartialEq)]
pub enum InlineBotResolve {
    Resolving {
        username: String,
        request: crate::ids::RequestId,
    },
    Resolved {
        username: String,
        user_id: i64,
        is_inline: Option<bool>,
    },
    Failed {
        username: String,
        reason: String,
    },
}

/// Phase D3c: `getChatEventLog` page size (schema 1.8.67, line 15252:
/// "up to 100"). Shared by the driver and the `has_more` heuristic in
/// `Session::apply` — a short page means the log is exhausted.
pub const CHAT_EVENT_LOG_PAGE_SIZE: i32 = 100;

/// Phase D3c: fetch state for one chat's `getChatEventLog` result
/// (schema 1.8.67, line 15252). Keyed by chat id. Every stage that waits
/// holds the request it waits for: the first page in `Loading`, an older
/// page in `OlderEvents::Loading` and the live poll in `LogPoll::Polling`
/// (both inside the loaded page). Only the answer of that request moves the
/// stage, so a page or poll asked under an earlier query or filter lands on
/// a log that no longer holds its id and is dropped. A refresh drops the
/// whole stage (`Idle`).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ChatEventLogFetch {
    /// Never asked, or cleared by a refresh.
    #[default]
    Idle,
    /// The first page is in flight.
    Loading {
        request: crate::ids::RequestId,
    },
    Loaded(ChatEventLogPage),
    Failed(String),
}

/// One chat's recent actions: what it is asked for (kept across
/// refreshes) and where the asking stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EventLog {
    /// The text search (`getChatEventLog.query`); empty = no search.
    pub query: String,
    /// The event-type filter (`chatEventLogFilters`); `None` = every type.
    pub filter: Option<ChatEventLogFilterSet>,
    /// The `user_ids` filter; empty = every admin.
    pub users: Vec<i64>,
    pub fetch: ChatEventLogFetch,
}

/// The live poll of a loaded log (tdesktop checks every five seconds).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LogPoll {
    #[default]
    Idle,
    /// The newest page is in flight.
    Polling { request: crate::ids::RequestId },
}

/// Phase D3c: one cached `getChatEventLog` result. Events arrive in
/// reverse chronological order (decreasing event `id`, schema 1.8.67,
/// line 15252); pages append older events, deduped by event id.
/// `older` says whether an older page is worth requesting.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatEventLogPage {
    pub events: Vec<ParsedChatEvent>,
    pub older: OlderEvents,
    pub poll: LogPoll,
}

/// Where the log's older events stand. A full last page is `Available`; a
/// short one `Exhausted`; an older page that was refused (or never sent) is
/// `Failed`, drawn with Retry, and asked again only from there.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum OlderEvents {
    #[default]
    Exhausted,
    Available,
    /// The older page is in flight.
    Loading {
        request: crate::ids::RequestId,
    },
    Failed(String),
}

impl ChatEventLogPage {
    /// Older events may exist (also after a failed ask: Retry asks again).
    pub fn has_more(&self) -> bool {
        !matches!(self.older, OlderEvents::Exhausted)
    }

    /// An older page may be asked for now: one exists and none is in flight.
    pub fn can_ask_older(&self) -> bool {
        matches!(self.older, OlderEvents::Available | OlderEvents::Failed(_))
    }

    /// Slice G2: distinct admin user ids (first-seen order) from a loaded
    /// page; drives the per-admin filter chips in the info panel. Chat
    /// senders (`MessageSender::Chat`) are not admins and are skipped.
    pub fn admin_user_ids(&self) -> Vec<i64> {
        let mut admins = Vec::new();
        for event in &self.events {
            if let MessageSender::User { user_id } = event.member_id
                && !admins.contains(&user_id)
            {
                admins.push(user_id);
            }
        }
        admins
    }
}

/// Phase D3c: relative timestamp for admin-log rows. The log only
/// covers the last 48 hours (schema 1.8.67, line 15252), so relative
/// forms are always meaningful; no date crate is pulled in for this.
/// Pure in `now_unix` for tests. `pub` (not `pub(crate)`) because the
/// `ui` module is built against the lib as an external crate.
pub fn event_log_relative_time_for(date_unix: i32, now_unix: i64) -> String {
    let age = now_unix.saturating_sub(i64::from(date_unix));
    if age < 60 {
        "just now".to_owned()
    } else if age < 3600 {
        format!("{}m ago", age / 60)
    } else if age < 86_400 {
        format!("{}h ago", age / 3600)
    } else {
        format!("{}d ago", age / 86_400)
    }
}

/// Phase D3c: relative timestamp for admin-log rows, against the
/// current wall clock. `pub` (not `pub(crate)`) because the `ui` module
/// is built against the lib as an external crate.
pub fn event_log_relative_time(date_unix: i32) -> String {
    let now_unix = crate::clock::SystemTime::now()
        .duration_since(crate::clock::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    event_log_relative_time_for(date_unix, now_unix)
}

/// Phase A1: wall-clock milliseconds. Used to timestamp
/// `supergroupFullInfo` arrivals so the slow-mode expiry decays locally.
pub fn unix_ms_now() -> u64 {
    crate::clock::SystemTime::now()
        .duration_since(crate::clock::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Phase 6: one rendered contacts-list row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRow {
    pub user_id: i64,
    pub name: String,
    pub status_text: String,
    pub is_online: bool,
    pub is_contact: bool,
    /// Sort key of the last-seen order (`contacts_index::last_seen_rank`).
    pub last_seen: i64,
}

/// `parity:platform-deep-links`: the actionable destination parsed out of
/// a `deepLinkInfo` answer. TDLib marks the action with
/// `textEntityTypeTextUrl` entities whose `url` is a `tg://` URL (see
/// `parse_deep_link_action` in `connect::deep_links`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLinkAction {
    /// `tg://resolve?domain=<username>` with optional `start=`,
    /// `post=`, `story=` query params. (`startgroup=` is out of slice
    /// and ignored.)
    OpenUsername {
        domain: String,
        start_param: Option<String>,
        post: Option<i64>,
        story_id: Option<i32>,
    },
    /// `tg://join?invite=<hash>`.
    JoinInvite { hash: String },
    /// `tg://openmessage?user_id=<id>&message_id=<id>`.
    OpenMessage { user_id: i64, message_id: i64 },
    /// `tg://privatepost?channel=<id>&post=<id>` (the `t.me/c/<id>/<msg>`
    /// form for private channels/supergroups). Resolved via `getChat`
    /// with the TDLib channel dialog id `-(10^12) - channel_id`, then
    /// jumps to the post like `post=`.
    OpenChannelPost { channel_id: i64, post: i64 },
    /// `tg://user?id=<id>`.
    OpenUser { user_id: i64 },
    /// `internalLinkTypePublicChat` with a `text=` draft: open the chat and
    /// prefill the composer (never sent).
    OpenPublicChatDraft { domain: String, draft: String },
    /// `internalLinkTypeMessage`: `getMessageLinkInfo(url)` finds the chat,
    /// message, thread and `?t=` timestamp.
    MessageLink { url: String },
    /// Result of [`Self::MessageLink`]: `getChat`, then jump to the message,
    /// open its thread and seek the media timestamp.
    OpenChatById {
        chat_id: i64,
        message_id: i64,
        media_timestamp: Option<i32>,
        thread_id: Option<i64>,
    },
    /// `addstickers` / `addemoji`: `searchStickerSet(name)`, then the set
    /// preview dialog.
    StickerSet { name: String },
    /// `+phone` / `tg://resolve?phone=`: `searchUserByPhoneNumber`.
    UserPhone { phone: String, draft: String },
    /// Result of [`Self::UserPhone`]: `createPrivateChat`, prefill `draft`.
    OpenUserDraft { user_id: i64, draft: String },
    /// `internalLinkTypeChatBoost`: `getChatBoostLinkInfo(url)` finds the
    /// channel.
    BoostLink { url: String },
    /// Result of [`Self::BoostLink`]: `getChat`, then the channel's info
    /// panel with its boost status and the Boost button.
    OpenChannelBoost { chat_id: i64 },
    /// `internalLinkTypeVideoChat`: open the group or channel, then offer
    /// its voice chat, video chat or live stream with the link's invite
    /// hash (`crate::call_link`).
    OpenVideoChat {
        domain: String,
        invite_hash: String,
        live_stream: bool,
    },
    /// Chosen share target: prefill the composer with `text`.
    ShareDraft { text: String },
    /// `internalLinkTypeGame`: resolve the bot, then pick a chat to send the
    /// game to (tdesktop `ShowShareGameBox`).
    ShareGame {
        domain: String,
        game_short_name: String,
    },
    /// `internalLinkTypeBotStartInGroup` / `internalLinkTypeBotAddToChannel`:
    /// resolve the bot, then pick the group or channel to add it to.
    AddBot {
        domain: String,
        invite: crate::bot_invite::Invite,
    },
    /// `internalLinkTypeWebApp`: resolve the bot, `searchWebApp`, the open
    /// box, then `getWebAppLinkUrl`.
    OpenWebAppLink {
        domain: String,
        short_name: String,
        start_parameter: String,
    },
    /// `internalLinkTypeMainWebApp`: resolve the bot, then `getMainWebApp`.
    OpenMainWebApp {
        domain: String,
        start_parameter: String,
    },
    /// `internalLinkTypeAttachmentMenuBot`: resolve the bot, add it to the
    /// attachment menu if needed, then `openWebApp` in the current chat.
    OpenAttachmentBot { domain: String, url: String },
    /// `internalLinkTypeBotInvite` (TDLib 1.8.71): resolve the bot; one the
    /// user owns opens the "Invite to Bot" box, any other its chat
    /// (tdesktop `ShowResolvedBotInvite`).
    InviteToBot { domain: String },
    /// `internalLinkTypeRequestManagedBot`: resolve the manager bot, then
    /// the "Create Bot" dialog with the suggested name and username.
    CreateManagedBot {
        domain: String,
        suggested_username: String,
        suggested_name: String,
    },
}

/// `parity:platform-deep-links`: the single active deep-link flow. One
/// slot, not a map — the app processes at most one launch link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLinkState {
    /// Checked invite awaiting explicit user confirmation; never auto-joins.
    InvitePreview {
        hash: String,
        title: String,
        member_count: i32,
        creates_join_request: bool,
        is_channel: bool,
        /// The `checkChatInviteLink` request that answered; the box is up
        /// for it.
        request: RequestId,
    },
    /// `getDeepLinkInfo` / `getInternalLinkType` in flight as `request`;
    /// only its answer or error moves the flow. `original` is the link text
    /// a `getInternalLinkType` lookup resolves (the proxy hand-off and the
    /// web fallback need it back); empty for a `getDeepLinkInfo` lookup.
    ResolvingInfo {
        request: RequestId,
        original: String,
    },
    /// `deepLinkInfo` answer parsed. The UI consumes this once: with an
    /// action it fires the follow-up request, otherwise (or when
    /// `need_update`) it shows `text` in a dialog.
    Info {
        text: String,
        need_update: bool,
        action: Option<DeepLinkAction>,
        /// The lookup request that answered.
        request: RequestId,
    },
    /// Follow-up request (`searchPublicChat` / `createPrivateChat` /
    /// `checkChatInviteLink` / confirmed `joinChatByInviteLink` / `getChat`) in flight.
    /// Only the answer or error of `request` leaves this stage.
    ResolvingChat {
        action: DeepLinkAction,
        request: RequestId,
    },
    /// Follow-up resolved to a chat; the UI consumes this once to open
    /// the chat (and jump / prefill / open the story per `action`).
    ChatReady {
        chat_id: ChatId,
        action: DeepLinkAction,
        /// The follow-up request that answered: what the open carries, so
        /// work queued by one flow (the Premium `/start`) is never done for
        /// another flow's chat.
        request: RequestId,
    },
    /// Info or error text for the UI to show in a dialog, consumed once.
    ShowText(String),
    /// A link that needs no follow-up request; the UI acts on it once.
    Ui(crate::deep_link_types::DeepLinkUi),
    /// TDLib calls the link unknown: the UI asks `getDeepLinkInfo` for it.
    Unknown { link: String },
}

/// The deep-link flow in progress: its stage and who started it, one value
/// (set when the flow starts, kept while it continues, gone with it).
/// `from_agent`: the flow was started by a step the agent UI driver
/// injected; the UI re-checks what an agent's flow opens
/// (`guard::with_injecting`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLinkFlow {
    pub stage: DeepLinkState,
    pub from_agent: bool,
    /// True when the link entered from the OS / launch args rather than
    /// inside an in-app chat (`internalLinkTypeOauth` requires this).
    pub from_outside: bool,
    /// The chat window the link was clicked in, whose boxes and chat open
    /// it takes (`None`: the main window). It lives and dies with the flow:
    /// every terminal state consumes the flow with it.
    pub window: Option<crate::ids::ChatId>,
}

impl DeepLinkState {
    /// The request a stage belongs to; answers of an older flow's requests
    /// are dropped by comparing it.
    pub fn request(&self) -> Option<RequestId> {
        match self {
            Self::InvitePreview { request, .. }
            | Self::ResolvingInfo { request, .. }
            | Self::Info { request, .. }
            | Self::ResolvingChat { request, .. } => Some(*request),
            Self::ChatReady { .. } | Self::ShowText(_) | Self::Ui(_) | Self::Unknown { .. } => None,
        }
    }
}
