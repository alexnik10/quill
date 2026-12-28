//! Chat state types: summaries, video-chat info, message helpers.
use super::*;

/// Outgoing read-receipt mark, derived on every draw from `last_read_outbox_message_id`.
/// Schema supports this; `0` means nothing outgoing has been read yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxReceiptView {
    /// Not an outgoing server message (incoming or still pending).
    None,
    /// Reached the server; peer has not read past this id.
    Sent,
    /// `last_read_outbox_message_id` is >= this outgoing id.
    Read,
}

/// A chat row's draft line (see [`ChatSummary::draft_preview`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftPreview {
    /// One line, trimmed; empty for a reply-only draft.
    pub text: String,
    pub reply: bool,
}

/// The chat row's preview line source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarLine {
    Text(String),
    Draft(DraftPreview),
}

/// The icon beside a chat row's date, derived on every draw from the last
/// outgoing message; never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatusIcon {
    None,
    /// Last outgoing message is still sending: a clock.
    Sending,
    /// Last outgoing message failed: a red "!".
    Failed,
    /// Delivered, not yet read: one check.
    Sent,
    /// Read by the peer: two checks.
    Read,
}

/// Slice B2: parse a bot deep link of the form
/// `t.me/<bot_username>?start=<start_parameter>` (with or without the
/// `https://` scheme) into `(bot_username, start_parameter)` — the two
/// pieces of `internalLinkTypeBotStart` (schema 1.8.67, line 9399) the
/// START button needs. Returns `None` for anything that isn't that shape
/// (different host, multi-segment path, missing/empty `start`).
/// URL-decoding of the parameter is deliberately skipped: the parameter
/// goes to `sendBotStartMessage` verbatim (schema line 12216), and
/// inventing a decode here would corrupt parameters the bot generated.
pub fn parse_bot_start_link(link: &str) -> Option<(String, String)> {
    let rest = link
        .strip_prefix("https://t.me/")
        .or_else(|| link.strip_prefix("http://t.me/"))
        .or_else(|| link.strip_prefix("https://telegram.me/"))
        .or_else(|| link.strip_prefix("t.me/"))?;
    let (path, query) = rest.split_once('?')?;
    if path.is_empty() || path.contains('/') {
        return None;
    }
    let parameter = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == "start")
        .map(|(_, value)| value.to_string())?;
    if parameter.is_empty() {
        return None;
    }
    Some((path.to_string(), parameter))
}

pub fn outgoing_status_label(pending: bool, receipt: OutboxReceiptView) -> &'static str {
    if pending {
        "You (sending)"
    } else {
        match receipt {
            OutboxReceiptView::Read => "You · read",
            OutboxReceiptView::Sent | OutboxReceiptView::None => "You · sent",
        }
    }
}

/// Compact local `HH:MM` timestamp for a TDLib `date` (unix seconds).
/// Returns `None` for `0`/negative (date absent).
pub fn message_time_hhmm(unix: i32) -> Option<String> {
    (unix > 0).then(|| crate::local_time::hhmm(&crate::local_time::civil_local(i64::from(unix))))
}

/// The chat-list row's view of `chat.last_message`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatLastMessage {
    pub id: MessageId,
    /// Unix seconds.
    pub date: i32,
    pub is_outgoing: bool,
    /// Who sent it: group previews name the sender ("Dad: …").
    pub sender: Option<MessageSender>,
    /// `message.sending_state`: drives the row's clock / failed mark.
    pub send_state: crate::telegram::envelope::MessageSendState,
}

impl LastPreview {
    /// A preview of `message` with the given text and nothing else: the
    /// plain row a test or a demo builds by hand.
    pub fn plain(text: impl Into<String>, message: ChatLastMessage) -> Self {
        Self {
            text: text.into(),
            style: ChatPreviewStyle::default(),
            sender: String::new(),
            thumb: None,
            message,
        }
    }
}

/// The chat-list row's view of the chat's last message, built whole by
/// [`LastPreview::from_message`] so the text, its style, its sender line, its
/// thumbnail and the message's identity never disagree. A chat with no last
/// message holds none.
#[derive(Debug, Clone)]
pub struct LastPreview {
    /// Sidebar preview from `updateChatLastMessage`. Not logged.
    pub text: String,
    /// Media icon + formatted-text entities for the last message (pure
    /// functions of the same content).
    pub style: ChatPreviewStyle,
    /// Sender name for the 3-line row ("You" for own messages, the author
    /// signature for signed channel posts, else the chat title — the list
    /// doesn't parse `sender_id`).
    pub sender: String,
    /// The last message's photo minithumbnail: the chat list shows it small
    /// before the preview text, as Telegram Desktop does. Never set for
    /// secret or spoiler photos.
    pub thumb: Option<std::sync::Arc<crate::telegram::envelope::MiniThumbnail>>,
    /// Identity, date and direction of `chat.last_message` for the row's
    /// timestamp and outgoing receipt.
    pub message: ChatLastMessage,
}

/// A chat's place in the main or archive list: TDLib's order and whether it
/// is pinned there. A chat that is not in a list holds none, so a removal
/// leaves no stale order or pin behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListPosition {
    pub order: i64,
    pub is_pinned: bool,
}

#[derive(Debug, Clone)]
pub struct ChatSummary {
    pub id: ChatId,
    pub title: String,
    pub kind: ChatKind,
    pub unread_count: i32,
    pub last_read_inbox_message_id: MessageId,
    pub last_read_outbox_message_id: MessageId,
    /// Where the chat stands in the main list (a non-zero `chatPosition`),
    /// `None` when it is not in it.
    pub main: Option<ListPosition>,
    /// `chatListArchive` placement (a non-zero `chatPosition`; the
    /// add/remove-from-list updates track `chat.chat_lists`, not rows).
    pub archive: Option<ListPosition>,
    /// `chatListFolder` membership: folder id → TDLib order
    /// (`updateNewChat` / `updateChatPosition` / `updateChatLastMessage` /
    /// `updateChatDraftMessage` positions; order 0 removes the entry).
    /// `is_pinned` is not tracked — pinned folder chats already sort first
    /// by order.
    pub folder_positions: BTreeMap<i32, i64>,
    /// `chat.notification_settings` / `updateChatNotificationSettings`.
    pub notification_settings: ChatNotificationSettings,
    /// The last message as the sidebar row shows it (`updateChatLastMessage`);
    /// `None` for an empty chat. Read through [`Self::last_preview`] and the
    /// accessors beside it.
    pub last: Option<LastPreview>,
    /// Senders with an active chat action (`updateChatAction`).
    pub sender_actions: Vec<super::chat_activity::SenderAction>,
    /// `chat.draft_message` text draft. Voice/rich drafts are not stored.
    pub draft: Option<ChatDraft>,
    /// Own `chatMemberStatus*` (`getChatMember` / `updateChatMember`), with
    /// the administrator rights or the restriction that belong to it. Read through
    /// [`Self::member_status`]; unknown until the first fetch completes,
    /// it drives the composer gate and the join/leave affordance.
    pub my_member: OwnMember,
    /// Phase 5.1: `supergroup.is_forum` (TDLib 1.8.67). `None` until
    /// `updateSupergroup` / the `getSupergroup` response resolves it; only
    /// meaningful for non-channel supergroups.
    pub is_forum: Option<bool>,
    /// Parity slice: `chat.photo.small` file id (`chatPhotoInfo`, schema
    /// 1.8.67 line 762). `None` when the chat has no photo. Updated by
    /// `updateChatPhoto`; the file itself lives in `Session::files`.
    pub photo_file_id: Option<i32>,
    /// The full default `chat.permissions` block
    /// (`chatPermissions`, schema 1.8.67 line 1070), refreshed by
    /// `updateChatPermissions` (line 10500). Drives the default chat
    /// permissions editor; `None` until a full block parses.
    pub permissions: Option<ChatPermissions>,
    /// Slice G1: `chat.can_be_deleted_for_all_users` (schema 1.8.67, line
    /// 3616), refreshed by `updateNewChat`. Gates `deleteChat` (schema
    /// line 11850).
    pub can_be_deleted_for_all_users: bool,
    /// Slice CL1: `chat.can_be_deleted_only_for_self` (schema 1.8.67,
    /// line 3604), refreshed by `updateNewChat`. Together with
    /// `can_be_deleted_for_all_users` gates `deleteChatHistory` (schema
    /// line 11845).
    pub can_be_deleted_only_for_self: bool,
    /// Slice CL1: `chat.is_marked_as_unread` (schema 1.8.67, lines
    /// 3600 / 3627), refreshed by `updateNewChat` and
    /// `updateChatIsMarkedAsUnread` (schema line 10588).
    pub is_marked_as_unread: bool,
    /// `chat.is_marked_as_spam` (TDLib 1.8.72): the server marked the chat
    /// as spam by itself, refreshed by `updateChatIsMarkedAsSpam`. A fact
    /// TDLib reports; `markChatAsNotSpam` removes it. Drives the auto-spam
    /// bar (tdesktop `ContactStatus` `Type::Spam`).
    pub is_marked_as_spam: bool,
    /// Slice CL3: `chat.unread_mention_count` (schema 1.8.67, lines
    /// 3611 / 3627), refreshed by `updateChatUnreadMentionCount`
    /// (schema line 10567). Drives the @ mention badge on the row.
    pub unread_mention_count: i32,
    /// Slice CL3: `chat.unread_reaction_count` (schema 1.8.67, lines
    /// 3612 / 3627), refreshed by `updateChatUnreadReactionCount`
    /// (schema line 10570). Drives the ♥ reaction badge on the row.
    pub unread_reaction_count: i32,
    /// B15: `chat.unread_poll_vote_count` (schema 1.8.67, line 3613),
    /// refreshed by `updateChatUnreadPollVoteCount` (line 10573) and
    /// `updateMessageContainsUnreadPollVotes` (line 10457). Drives the
    /// poll-vote badge on the row and "Read all poll votes".
    pub unread_poll_vote_count: i32,
    /// Slice CL3: `chat.can_be_reported` (schema 1.8.67, lines 3606 /
    /// 3627). Gates the row-menu Report item (`reportChat`, schema
    /// line 15693).
    pub can_be_reported: bool,
    /// Slice CL3: the peer is on `blockListMain` (`chat.block_list`,
    /// schema 1.8.67 lines 3627 / 9692), refreshed by
    /// `updateChatBlockList` (schema line 10594). Drives the
    /// row-menu Block/Unblock label.
    pub blocked: bool,
    /// Phase B1: latest known `SecretChatState` for `ChatKind::Secret`
    /// chats (from `updateSecretChat` / `getSecretChat`, schema 1.8.67
    /// lines 10741 / 2816). `None` for other chat kinds and until the
    /// state resolves. Only `Ready` chats can send.
    pub secret_state: Option<SecretChatState>,
    /// Phase B4: `chat.message_auto_delete_time` (schema 1.8.67, lines
    /// 3616 / 3627) — the chat-level auto-delete or self-destruct
    /// (secret chats) timer, in seconds; 0 when disabled. Set by
    /// `updateNewChat`, refreshed by `updateChatMessageAutoDeleteTime`.
    pub message_auto_delete_time: i32,
    /// Phase C3a: `chat.video_chat` (`videoChat`, schema 1.8.67, lines
    /// 3576 / 3579 / 3627). `None` when the chat has no active video
    /// chat. Set by `updateNewChat`, refreshed by `updateChatVideoChat`.
    pub video_chat: Option<VideoChatInfo>,
}

/// Phase C3a: a chat's active video chat (`videoChat`, schema 1.8.67,
/// line 3579).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoChatInfo {
    pub group_call_id: i32,
    pub has_participants: bool,
    /// The "join as" chosen last time (`videoChat.default_participant_id`).
    pub default_participant_id: Option<MessageSender>,
}

/// What a chat's voice chat is, for everything that shows it: the chat
/// list badge, the bar over the history and the header button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatCall {
    /// No call (or `videoChat` with group call id 0).
    None,
    /// A call nobody is in: the header button joins it, unlit, and no bar
    /// shows (tdesktop `GroupCallBarContentByCall`: `shown = count > 0`).
    Empty,
    /// Someone is in it: the bar, the badge and a lit button.
    Live,
}

impl ChatCall {
    pub fn of(video_chat: Option<&VideoChatInfo>) -> Self {
        match video_chat {
            Some(call) if call.group_call_id != 0 && call.has_participants => Self::Live,
            Some(call) if call.group_call_id != 0 => Self::Empty,
            _ => Self::None,
        }
    }
}

/// The administrator rights of the viewer's own membership
/// (`chatAdministratorRights`, TDLib 1.8.67, schema line 1092). Each is
/// `Some` only when the rights block parsed; `None` means the right is not
/// stated, and a bare administrator still posts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdminRights {
    /// `can_post_messages`.
    pub post_messages: Option<bool>,
    /// `can_invite_users`: gates invite-link and join-request management.
    pub invite_users: Option<bool>,
    /// `can_change_info`: gates `toggleSupergroupSignMessages` in channels.
    pub change_info: Option<bool>,
    /// `can_send_welcome_messages`: gates welcome-message management.
    pub send_welcome_messages: Option<bool>,
    /// `can_promote_members`: gates admin management.
    pub promote_members: Option<bool>,
    /// `can_restrict_members`: gates restricting and banning members.
    pub restrict_members: Option<bool>,
    /// `can_pin_messages`: gates album pin and unpin.
    pub pin_messages: Option<bool>,
}

/// The viewer's own membership in a chat: the `chatMemberStatus*` with what
/// belongs to that status, one value. Administrator rights and a personal
/// restriction exist only under their own status, so a change of status
/// drops them with the old one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OwnMember {
    /// The own member record has not arrived (or no probe was made).
    #[default]
    Unknown,
    /// The probe found no member record (not a member, no access): there is
    /// no status and no personal restriction to find.
    /// The status `updateSupergroup` gave, when it had one, is kept.
    NoRecord(Option<ChannelMemberStatus>),
    /// `chatMemberStatusAdministrator` known only from `updateSupergroup`:
    /// its rights were not read, so the own-member probe is still due.
    AdminRightsUnread,
    /// Any status but administrator or restricted.
    Other(ChannelMemberStatus),
    /// `chatMemberStatusRestricted`: its rights and end date, `None` while
    /// only the status is known (`updateSupergroup`, an optimistic change).
    Restricted(Option<crate::telegram::envelope::MemberRestriction>),
    Administrator(AdminRights),
}

impl OwnMember {
    /// The membership for `status` with `rights` (kept only for an
    /// administrator).
    pub fn of(status: Option<ChannelMemberStatus>, rights: AdminRights) -> Self {
        match status {
            None => Self::Unknown,
            Some(ChannelMemberStatus::Administrator) => Self::Administrator(rights),
            Some(ChannelMemberStatus::Restricted) => Self::Restricted(None),
            Some(other) => Self::Other(other),
        }
    }

    pub fn status(&self) -> Option<ChannelMemberStatus> {
        match self {
            Self::Unknown | Self::NoRecord(None) => None,
            Self::NoRecord(Some(status)) | Self::Other(status) => Some(*status),
            Self::AdminRightsUnread => Some(ChannelMemberStatus::Administrator),
            Self::Restricted(_) => Some(ChannelMemberStatus::Restricted),
            Self::Administrator(_) => Some(ChannelMemberStatus::Administrator),
        }
    }
}

impl ChatSummary {
    /// The chat's place in the archive (`archived`) or the main list.
    pub fn position_mut(&mut self, archived: bool) -> Option<&mut ListPosition> {
        if archived {
            self.archive.as_mut()
        } else {
            self.main.as_mut()
        }
    }

    pub fn in_main_list(&self) -> bool {
        self.main.is_some()
    }

    pub fn in_archive(&self) -> bool {
        self.archive.is_some()
    }

    /// The main list's order, 0 when the chat is not in it.
    pub fn order(&self) -> i64 {
        self.main.map_or(0, |position| position.order)
    }

    pub fn is_pinned(&self) -> bool {
        self.main.is_some_and(|position| position.is_pinned)
    }

    /// The archive's order, 0 when the chat is not in it.
    pub fn archive_order(&self) -> i64 {
        self.archive.map_or(0, |position| position.order)
    }

    pub fn archive_is_pinned(&self) -> bool {
        self.archive.is_some_and(|position| position.is_pinned)
    }

    /// Whether the chat is pinned in the list (`main` or `archive`).
    pub fn is_pinned_in(&self, archived: bool) -> bool {
        if archived {
            self.archive_is_pinned()
        } else {
            self.is_pinned()
        }
    }

    /// `(count, is_dot)` for a row's unread badge, or `None` when it shows
    /// none: a marked-as-unread chat shows a dot even with zero unread; with
    /// mentions and a single unread message the `@` badge carries it
    /// (TGX `setCounter`); otherwise the unread count wins.
    pub fn unread_indicator(&self) -> Option<(i32, bool)> {
        if self.unread_count == 0 && self.is_marked_as_unread {
            Some((0, true))
        } else if self.unread_mention_count > 0 && self.unread_count == 1 {
            None
        } else if self.unread_count > 0 {
            Some((self.unread_count, false))
        } else {
            None
        }
    }

    /// Parity slice 4: `chat.permissions.can_send_basic_messages`
    /// (`chatPermissions`, schema 1.8.67 line 1070), read from the one
    /// permissions block `updateChatPermissions` (line 10500) keeps fresh;
    /// true while no block parsed. Gates the topic composer alongside
    /// `ForumTopic.is_closed`.
    pub fn can_send_basic_messages(&self) -> bool {
        self.permissions
            .is_none_or(|permissions| permissions.can_send_basic_messages)
    }

    /// The sidebar preview text; empty for an empty chat.
    pub fn last_preview(&self) -> &str {
        self.last.as_ref().map_or("", |last| last.text.as_str())
    }

    /// The media icon and entities of the preview.
    pub fn last_preview_style(&self) -> &ChatPreviewStyle {
        static NONE: std::sync::OnceLock<ChatPreviewStyle> = std::sync::OnceLock::new();
        match &self.last {
            Some(last) => &last.style,
            None => NONE.get_or_init(ChatPreviewStyle::default),
        }
    }

    /// The sender line of the 3-line row; empty for an empty chat.
    pub fn last_preview_sender(&self) -> &str {
        self.last.as_ref().map_or("", |last| last.sender.as_str())
    }

    /// The photo thumbnail shown before the preview text.
    pub fn last_preview_thumb(
        &self,
    ) -> Option<&std::sync::Arc<crate::telegram::envelope::MiniThumbnail>> {
        self.last.as_ref().and_then(|last| last.thumb.as_ref())
    }

    /// Identity, date and direction of the last message.
    pub fn last_message(&self) -> Option<&ChatLastMessage> {
        self.last.as_ref().map(|last| &last.message)
    }

    pub fn last_message_mut(&mut self) -> Option<&mut ChatLastMessage> {
        self.last.as_mut().map(|last| &mut last.message)
    }

    /// Delivery state of the last message when it is outgoing: read once
    /// the peer's read cursor reaches it.
    pub fn last_message_receipt(&self) -> OutboxReceiptView {
        match self.last_message().copied() {
            Some(last) if last.is_outgoing => {
                if last.id.0 <= self.last_read_outbox_message_id.0 {
                    OutboxReceiptView::Read
                } else {
                    OutboxReceiptView::Sent
                }
            }
            _ => OutboxReceiptView::None,
        }
    }

    pub fn supported(&self) -> bool {
        self.kind.is_supported_chat()
    }

    /// `chatTypeSupergroup` with `is_channel: true`.
    pub fn is_channel(&self) -> bool {
        self.kind.is_channel()
    }

    /// Whether the composer is shown for this chat. In 2.3 admins get the
    /// composer in broadcast channels (derived from own membership, see
    /// `channel_admin_can_post`); everyone else in a channel keeps it hidden.
    /// Phase B1: secret chats keep the composer only while their state is
    /// `Ready` — a Pending chat is still handshaking and a Closed chat can
    /// never send again. All other supported chats keep the composer.
    pub fn can_post(&self) -> bool {
        if self.is_channel() {
            return self.channel_admin_can_post();
        }
        if matches!(self.kind, ChatKind::Secret { .. }) {
            return self.secret_state == Some(SecretChatState::Ready);
        }
        self.supported()
    }

    /// Phase B1: the secret-chat id behind a secret chat, if any.
    pub fn secret_chat_id(&self) -> Option<i32> {
        match self.kind {
            ChatKind::Secret { secret_chat_id, .. } => Some(secret_chat_id),
            _ => None,
        }
    }

    /// 2.3: channel posting rights derive from own membership. The creator
    /// always posts; an administrator posts unless their
    /// `rights.can_post_messages` is explicitly false. Unknown/absent
    /// membership (or any other status) keeps the composer hidden.
    pub fn channel_admin_can_post(&self) -> bool {
        match &self.my_member {
            OwnMember::Other(ChannelMemberStatus::Creator) => true,
            OwnMember::Administrator(rights) => rights.post_messages.unwrap_or(true),
            // Rights not read yet: a bare administrator posts.
            OwnMember::AdminRightsUnread
            | OwnMember::NoRecord(Some(ChannelMemberStatus::Administrator)) => true,
            _ => false,
        }
    }

    /// The viewer's own membership status; `None` until it is fetched.
    pub fn member_status(&self) -> Option<ChannelMemberStatus> {
        self.my_member.status()
    }

    /// Record a status with no administrator rights read (an
    /// administrator "posts" and holds no explicit right).
    pub fn assume_member_status(&mut self, status: Option<ChannelMemberStatus>) {
        self.my_member = OwnMember::of(status, AdminRights::default());
    }

    /// The viewer's own restriction; `None` when not restricted or not
    /// fetched yet ([`Self::rights_fetched`] tells them apart).
    pub fn restriction(&self) -> Option<crate::telegram::envelope::MemberRestriction> {
        match self.my_member {
            OwnMember::Restricted(restriction) => restriction,
            _ => None,
        }
    }

    /// The own membership says whether the viewer is restricted, so a
    /// missing restriction means "not restricted" rather than "unknown":
    /// false while the status is unknown or restricted with no details yet.
    pub fn rights_fetched(&self) -> bool {
        !matches!(
            self.my_member,
            OwnMember::Unknown | OwnMember::AdminRightsUnread | OwnMember::Restricted(None)
        )
    }

    /// The probe found no member record (not a member, no access): there is
    /// no personal restriction to find. A status already known from
    /// `updateSupergroup` is kept.
    pub fn note_no_member_record(&mut self) {
        if !self.rights_fetched() {
            self.my_member = OwnMember::NoRecord(self.member_status());
        }
    }

    /// Adopt the status `updateSupergroup` gave. An administrator's rights
    /// and a restricted member's details were not read, so the own-member
    /// probe stays due for them; any other status has nothing more to read.
    /// The same status again keeps what a probe already read.
    pub fn adopt_status_only(&mut self, status: ChannelMemberStatus) {
        if self.member_status() == Some(status) {
            return;
        }
        self.my_member = match status {
            ChannelMemberStatus::Restricted => OwnMember::Restricted(None),
            ChannelMemberStatus::Administrator => OwnMember::AdminRightsUnread,
            other => OwnMember::Other(other),
        };
    }

    /// Record own channel membership (`getChatMember` / `updateChatMember` /
    /// join/leave responses). `admin_can_post_messages` is the parsed
    /// `rights.can_post_messages` for an administrator, `None` otherwise.
    /// Returns true when the status changed.
    pub fn set_member_status(
        &mut self,
        status: ChannelMemberStatus,
        admin_can_post_messages: Option<bool>,
    ) -> bool {
        let changed = self.member_status() != Some(status);
        // A new status drops the rights and the restriction of the old one
        // whole; the same restricted status keeps the details it has.
        if let (OwnMember::Restricted(_), ChannelMemberStatus::Restricted) =
            (self.my_member, status)
        {
            return changed;
        }
        self.my_member = OwnMember::of(
            Some(status),
            AdminRights {
                post_messages: admin_can_post_messages,
                ..AdminRights::default()
            },
        );
        changed
    }

    /// Phase D3a: whether the current user may manage this chat's invite
    /// links and join requests. The creator always can; an administrator
    /// needs the explicit `can_invite_users` right. An absent rights block
    /// keeps the gate closed rather than fabricating a right.
    pub fn can_invite_users(&self) -> bool {
        match &self.my_member {
            OwnMember::Other(ChannelMemberStatus::Creator) => true,
            OwnMember::Administrator(rights) => rights.invite_users.unwrap_or(false),
            _ => false,
        }
    }

    /// Phase D3a: record `rights.can_invite_users` (`None` for non-admin
    /// statuses or an absent rights block).
    pub fn set_admin_can_invite_users(&mut self, can_invite_users: Option<bool>) {
        if let OwnMember::Administrator(rights) = &mut self.my_member {
            rights.invite_users = can_invite_users;
        }
    }

    /// Slice G2: record `rights.can_change_info` (`None` for non-admin
    /// statuses or an absent rights block).
    pub fn set_admin_can_change_info(&mut self, can_change_info: Option<bool>) {
        if let OwnMember::Administrator(rights) = &mut self.my_member {
            rights.change_info = can_change_info;
        }
    }

    /// Slice G2: whether the current user may change this chat's info.
    /// The creator always can; an administrator needs the explicit
    /// `can_change_info` right.
    pub fn can_change_info(&self) -> bool {
        match &self.my_member {
            OwnMember::Other(ChannelMemberStatus::Creator) => true,
            OwnMember::Administrator(rights) => rights.change_info.unwrap_or(false),
            _ => false,
        }
    }

    /// Slice G2: record `rights.can_send_welcome_messages` (`None` for
    /// non-admin statuses or an absent rights block).
    pub fn set_admin_can_send_welcome_messages(&mut self, can_send: Option<bool>) {
        if let OwnMember::Administrator(rights) = &mut self.my_member {
            rights.send_welcome_messages = can_send;
        }
    }

    /// Slice G2: whether the current user may manage this chat's welcome
    /// messages. The creator always can; an administrator needs the
    /// explicit `can_send_welcome_messages` right.
    pub fn can_send_welcome_messages(&self) -> bool {
        match &self.my_member {
            OwnMember::Other(ChannelMemberStatus::Creator) => true,
            OwnMember::Administrator(rights) => rights.send_welcome_messages.unwrap_or(false),
            _ => false,
        }
    }

    /// Phase D3b: whether the current user may manage this chat's
    /// administrators (view the admin list, promote/demote members, edit
    /// admin rights). The creator always can; an administrator needs the
    /// explicit `can_promote_members` right. An absent rights block keeps
    /// the gate closed rather than fabricating a right.
    pub fn can_manage_admins(&self) -> bool {
        match &self.my_member {
            OwnMember::Other(ChannelMemberStatus::Creator) => true,
            OwnMember::Administrator(rights) => rights.promote_members.unwrap_or(false),
            _ => false,
        }
    }

    /// Phase D3c: whether the current user is the creator or an
    /// administrator of this chat (own membership, probed via
    /// `getChatMember`). Unlike `can_manage_admins` (D3b, which needs the
    /// explicit `can_promote_members` right) and `can_invite_users`
    /// (D3a, `can_invite_users`), the event log requires only
    /// administrator rights (schema 1.8.67, line 15252), so any
    /// administrator qualifies. Unknown status keeps the gate closed.
    pub fn is_admin_or_creator(&self) -> bool {
        matches!(
            self.member_status(),
            Some(ChannelMemberStatus::Creator | ChannelMemberStatus::Administrator)
        )
    }

    /// Phase D3b: record `rights.can_promote_members` (`None` for
    /// non-admin statuses or an absent rights block).
    pub fn set_admin_can_promote_members(&mut self, can_promote_members: Option<bool>) {
        if let OwnMember::Administrator(rights) = &mut self.my_member {
            rights.promote_members = can_promote_members;
        }
    }

    /// Slice G1: whether the current user may restrict or ban this chat's
    /// members (`setChatMemberStatus` with a restricted or banned status
    /// requires the `can_restrict_members` administrator right, schema
    /// 1.8.67 lines 13586-13587). The creator always can; an administrator
    /// needs the explicit right. Unknown status or an absent rights block
    /// keeps the gate closed.
    pub fn can_restrict_members(&self) -> bool {
        match &self.my_member {
            OwnMember::Other(ChannelMemberStatus::Creator) => true,
            OwnMember::Administrator(rights) => rights.restrict_members.unwrap_or(false),
            _ => false,
        }
    }

    /// Slice G1: record `rights.can_restrict_members` (`None` for
    /// non-admin statuses or an absent rights block).
    pub fn set_admin_can_restrict_members(&mut self, can_restrict_members: Option<bool>) {
        if let OwnMember::Administrator(rights) = &mut self.my_member {
            rights.restrict_members = can_restrict_members;
        }
    }

    /// MED1: whether the current user may pin messages in this chat
    /// (`pinChatMessage`, schema 1.8.67 line 13559). Private and secret
    /// chats allow own-side pins; the creator always can; an
    /// administrator needs the explicit `can_pin_messages` right
    /// (`chatAdministratorRights`, schema line 1092); basic-group and
    /// supergroup members need the `can_pin_messages` member right
    /// (`chatPermissions`, schema line 1070). Unknown status keeps the
    /// gate closed rather than fabricating a right.
    pub fn can_pin_messages(&self) -> bool {
        use crate::telegram::envelope::ChatKind;
        match &self.kind {
            ChatKind::Private { .. } | ChatKind::Secret { .. } => true,
            _ => match &self.my_member {
                OwnMember::Other(ChannelMemberStatus::Creator) => true,
                OwnMember::Administrator(rights) => rights.pin_messages.unwrap_or(false),
                _ => self
                    .permissions
                    .as_ref()
                    .is_some_and(|p| p.can_pin_messages),
            },
        }
    }

    /// Record the own member record (`getChatMember(me)` /
    /// `updateChatMember`): the status, the rights of an administrator and
    /// the restriction of a restricted member land together.
    pub fn record_own_member(
        &mut self,
        status: ChannelMemberStatus,
        rights: AdminRights,
        restriction: Option<crate::telegram::envelope::MemberRestriction>,
    ) {
        self.my_member = match (status, restriction) {
            (ChannelMemberStatus::Restricted, restriction) => OwnMember::Restricted(restriction),
            (status, _) => OwnMember::of(Some(status), rights),
        };
    }

    /// MED1: record `rights.can_pin_messages` (`None` for non-admin
    /// statuses or an absent rights block).
    pub fn set_admin_can_pin_messages(&mut self, can_pin_messages: Option<bool>) {
        if let OwnMember::Administrator(rights) = &mut self.my_member {
            rights.pin_messages = can_pin_messages;
        }
    }

    pub fn is_forum_chat(&self) -> bool {
        self.is_forum == Some(true)
    }

    pub fn is_muted(&self) -> bool {
        self.notification_settings.is_muted()
    }

    /// Slice CL2: the TGX unread-filter predicate
    /// (`ChatFilter.unreadFilter.accept`: `unreadCount > 0 ||
    /// isMarkedAsUnread`) — drives the Unread category chip.
    pub fn is_unread(&self) -> bool {
        self.unread_count > 0 || self.is_marked_as_unread
    }

    /// Phase B4: the chat-level timer status line — "Self-destruct: 1h"
    /// for secret chats, "Auto-delete: 7d" for other chats
    /// (`chat.message_auto_delete_time`, schema 1.8.67 lines 3616 /
    /// 3627). `None` when the timer is disabled.
    pub fn ttl_status_line(&self) -> Option<String> {
        if self.message_auto_delete_time <= 0 {
            return None;
        }
        let label = crate::telegram::envelope::format_ttl_setting(self.message_auto_delete_time);
        let noun = if matches!(self.kind, ChatKind::Secret { .. }) {
            "Self-destruct"
        } else {
            "Auto-delete"
        };
        Some(format!("{noun}: {label}"))
    }

    pub fn is_peer_typing(&self) -> bool {
        self.sender_actions
            .iter()
            .any(|a| a.action == ChatAction::Typing)
    }

    /// Records (or, for `Cancel`/`Other`, clears) one sender's action.
    /// `name` is the first name shown in groups. TDLib sends the
    /// `Cancel` when an action expires, so no local timer is needed.
    pub fn set_sender_action(&mut self, sender: MessageSender, action: ChatAction, name: String) {
        self.sender_actions
            .retain(|existing| existing.sender != sender);
        if !matches!(action, ChatAction::Cancel | ChatAction::Other) {
            self.sender_actions
                .push(super::chat_activity::SenderAction {
                    sender,
                    action,
                    name,
                });
        }
    }

    /// The peer-activity line for the chat row and header, in
    /// Telegram Desktop's wording ("typing", "Dana is recording a voice
    /// message"); private chats omit the name.
    pub fn peer_activity(&self) -> Option<super::chat_activity::ActivityLine> {
        let named = !matches!(
            self.kind,
            ChatKind::Private { .. } | ChatKind::Secret { .. }
        );
        super::chat_activity::activity_line(&self.sender_actions, named)
    }

    /// Text of [`Self::peer_activity`].
    pub fn peer_activity_label(&self) -> Option<String> {
        self.peer_activity().map(|line| line.text)
    }

    /// The draft the chat row shows in place of the last message, as
    /// Telegram Desktop decides it (`dialogs_layout.cpp`, `cloudDraft`):
    /// only when the chat has no unread messages (a newer incoming
    /// message wins) and is not a forum. A reply-only draft shows too.
    pub fn draft_preview(&self) -> Option<DraftPreview> {
        let draft = self.draft.as_ref()?;
        if self.unread_count > 0 || self.is_marked_as_unread || self.is_forum_chat() {
            return None;
        }
        let text = draft.preview_text().replace('\n', " ").trim().to_string();
        let reply = draft.reply.is_some();
        (!text.is_empty() || reply).then_some(DraftPreview { text, reply })
    }

    /// What the row's preview line shows: a plain string, or a draft
    /// (drawn with a red "Draft:" prefix).
    pub fn sidebar_line(&self) -> SidebarLine {
        if let Some(reason) = self.kind.gate_reason() {
            return SidebarLine::Text(reason.to_string());
        }
        if matches!(self.kind, ChatKind::Secret { .. })
            && self.secret_state == Some(SecretChatState::Closed)
        {
            return SidebarLine::Text("Secret chat closed".into());
        }
        if let Some(label) = self.peer_activity_label() {
            return SidebarLine::Text(label);
        }
        if let Some(draft) = self.draft_preview() {
            return SidebarLine::Draft(draft);
        }
        SidebarLine::Text(if !self.last_preview().is_empty() {
            self.last_preview().to_string()
        } else if self.unread_count > 0 {
            format!("{} unread", self.unread_count)
        } else if matches!(self.kind, ChatKind::Secret { .. }) {
            "Secret chat".into()
        } else {
            "No messages yet".into()
        })
    }

    pub fn sidebar_preview(&self) -> String {
        use crate::lang::{keys, tr};
        match self.sidebar_line() {
            SidebarLine::Text(text) => text,
            SidebarLine::Draft(draft) if draft.text.is_empty() => {
                tr(keys::Q_CHATLIST_DRAFT_2).to_string()
            }
            SidebarLine::Draft(draft) => {
                format!("{}{}", tr(keys::Q_CHATLIST_DRAFT_3), draft.text)
            }
        }
    }

    /// The status mark beside the row's date. Telegram Desktop shows one
    /// only for an outgoing last message and never beside a draft.
    pub fn row_status(&self) -> RowStatusIcon {
        use crate::telegram::envelope::MessageSendState;
        let Some(last) = self.last_message().copied().filter(|last| last.is_outgoing) else {
            return RowStatusIcon::None;
        };
        if self.draft_preview().is_some() {
            return RowStatusIcon::None;
        }
        match last.send_state {
            MessageSendState::Pending => RowStatusIcon::Sending,
            MessageSendState::Failed { .. } => RowStatusIcon::Failed,
            MessageSendState::Sent => match self.last_message_receipt() {
                OutboxReceiptView::Read => RowStatusIcon::Read,
                OutboxReceiptView::Sent => RowStatusIcon::Sent,
                OutboxReceiptView::None => RowStatusIcon::None,
            },
        }
    }

    pub fn outbox_receipt(&self, message: &HistoryMessage) -> OutboxReceiptView {
        if !message.is_outgoing || message.pending() {
            return OutboxReceiptView::None;
        }
        if self.last_read_outbox_message_id.0 > 0
            && message.id.0 <= self.last_read_outbox_message_id.0
        {
            OutboxReceiptView::Read
        } else {
            OutboxReceiptView::Sent
        }
    }
}

/// A pair of TDLib unread totals: everything, and the unmuted subset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnreadPair {
    pub all: i32,
    pub unmuted: i32,
}

/// What a folder tab shows for its unread chats (tdesktop
/// `chat_filters_tabs_strip.cpp`): the count, and whether every counted
/// chat is muted (the badge is then drawn in the muted color).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderBadge {
    pub count: i32,
    pub muted: bool,
}

impl UnreadPair {
    /// Folder tab badge from this list's unread-chat pair. With
    /// `include_muted` off only the unmuted chats count; with it on, the
    /// badge is muted-styled when all counted chats are muted. `None` when
    /// there is nothing to show.
    pub fn folder_badge(self, include_muted: bool) -> Option<FolderBadge> {
        let muted_part = (self.all - self.unmuted).max(0);
        let count = if include_muted {
            self.all
        } else {
            self.unmuted
        };
        (count > 0).then_some(FolderBadge {
            count,
            muted: include_muted && count == muted_part,
        })
    }
}

/// Server-side unread totals for one chat list. `None` until the matching
/// update has arrived (TDLib sends them only with a message database).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListUnreadTotals {
    /// `updateUnreadMessageCount`: unread messages. TDLib counts a chat
    /// marked as unread as one message, like tdesktop's "marks".
    pub messages: Option<UnreadPair>,
    /// `updateUnreadChatCount`: chats with unread messages or marked unread.
    pub chats: Option<UnreadPair>,
}

/// Totals for the main list and the archive (the only lists the badge
/// reads; folder lists are ignored).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnreadTotals {
    pub main: ListUnreadTotals,
    pub archive: ListUnreadTotals,
}

impl UnreadTotals {
    pub(crate) fn list_mut(&mut self, list: &ChatList) -> Option<&mut ListUnreadTotals> {
        match list {
            ChatList::Main => Some(&mut self.main),
            ChatList::Archive => Some(&mut self.archive),
            ChatList::Folder(_) | ChatList::Unknown => None,
        }
    }
}
