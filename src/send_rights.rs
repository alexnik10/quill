//! What the viewer may send in a group, and the sentence that says why not.
//!
//! Telegram Desktop decides this in `Data::CanSendAnyOf` and
//! `Data::RestrictionError` (data/data_chat_participant_status.cpp): a
//! right is allowed only when the group's default rights and the member's
//! own restriction both allow it, administrators are never restricted, and
//! the refusal text depends on whether everyone is restricted ("Sending
//! photos isn't allowed in this group."), only this member is ("The admins
//! of this group restricted you from sending photos here."), or the member
//! is restricted until a date. In a private chat the only refusal is the
//! user's own: they accept no voice or video messages (`amRestricted` for
//! `VoiceMessagesForbidden`, "{user} doesn't accept voice messages.").
//! Pure logic; the UI reads it to replace the composer, to refuse a
//! recording or an attachment, and to explain why.
#![deny(clippy::indexing_slicing)]

use crate::composer::AttachmentKind;
use crate::lang::{keys, tr_with};
use crate::state::{ChatSummary, Session};
use crate::telegram::envelope::UserStatusKind;
use crate::telegram::envelope::{
    ChannelMemberStatus, ChatKind, ChatPermissions, MemberRestriction,
};

/// One thing a member can be forbidden to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendKind {
    /// Plain text (`ChatRestriction::SendOther`, `can_send_basic_messages`).
    Message,
    Photos,
    Videos,
    Music,
    Files,
    VoiceMessages,
    VideoMessages,
    /// Stickers and GIFs share `can_send_other_messages` in TDLib.
    Stickers,
    Gifs,
    Inline,
    Polls,
}

impl SendKind {
    /// Every kind a member can lose, polls last.
    pub const ALL: [SendKind; 11] = [
        SendKind::Message,
        SendKind::Photos,
        SendKind::Videos,
        SendKind::Music,
        SendKind::Files,
        SendKind::VoiceMessages,
        SendKind::VideoMessages,
        SendKind::Stickers,
        SendKind::Gifs,
        SendKind::Inline,
        SendKind::Polls,
    ];

    /// The `chatPermissions` flag behind this kind (schema 1.8.67).
    pub fn granted_by(self, permissions: &ChatPermissions) -> bool {
        match self {
            SendKind::Message => permissions.can_send_basic_messages,
            SendKind::Photos => permissions.can_send_photos,
            SendKind::Videos => permissions.can_send_videos,
            SendKind::Music => permissions.can_send_audios,
            SendKind::Files => permissions.can_send_documents,
            SendKind::VoiceMessages => permissions.can_send_voice_notes,
            SendKind::VideoMessages => permissions.can_send_video_notes,
            SendKind::Stickers | SendKind::Gifs | SendKind::Inline => {
                permissions.can_send_other_messages
            }
            SendKind::Polls => permissions.can_send_polls,
        }
    }

    /// The kind an attachment is sent as.
    pub fn of_attachment(kind: AttachmentKind) -> Self {
        match kind {
            AttachmentKind::Photo => SendKind::Photos,
            AttachmentKind::Video => SendKind::Videos,
            AttachmentKind::Document => SendKind::Files,
            AttachmentKind::VideoNote => SendKind::VideoMessages,
        }
    }
}

/// Telegram's "Verification Codes" account (tdesktop `isVerifyCodes`).
const VERIFICATION_CODES_USER_ID: i64 = 489_000;

/// A restriction this far ahead counts as permanent (Telegram: more than
/// 366 days, or zero).
const FOREVER_SECS: i64 = 366 * 24 * 3600;

/// The facts the decision reads.
#[derive(Debug, Clone)]
pub struct SendRights {
    /// A basic group or supergroup. Private chats and channels have no
    /// group rights to enforce here.
    pub group: bool,
    /// The viewer's own status, once known.
    pub status: Option<ChannelMemberStatus>,
    /// The group's default rights; unknown rights allow everything.
    pub defaults: Option<ChatPermissions>,
    /// The viewer's own restriction.
    pub restriction: Option<MemberRestriction>,
    /// Now, in unix seconds.
    pub now: i64,
    /// The private chat's user, by name, when they accept no voice or
    /// video messages (`userFullInfo.has_restricted_voice_and_video_note_messages`).
    pub voice_refused_by: Option<String>,
}

impl SendRights {
    /// The viewer's rights in `chat`. Basic groups take the status from the
    /// session (`updateBasicGroup`), supergroups from the chat itself.
    pub fn for_chat(session: &Session, chat: &ChatSummary, now: i64) -> Self {
        let (group, status) = match chat.kind {
            ChatKind::BasicGroup { basic_group_id } => (
                true,
                session
                    .groups
                    .basic_group_status
                    .get(&basic_group_id)
                    .copied(),
            ),
            // Broadcast channels: only admins post, the channel footer owns it.
            // `updateSupergroup` carries the viewer's current status, a
            // promotion or demotion included, before any member fetch.
            ChatKind::Supergroup {
                supergroup_id,
                is_channel: false,
            } => (
                true,
                session
                    .supergroup_own_status(supergroup_id)
                    .filter(|status| *status != ChannelMemberStatus::Unknown)
                    .or_else(|| chat.member_status()),
            ),
            _ => (false, None),
        };
        let voice_refused_by = match chat.kind {
            ChatKind::Private { user_id } => session
                .user_full_info(user_id.0)
                .filter(|info| info.voice_notes_restricted)
                .map(|_| chat.title.clone()),
            _ => None,
        };
        Self {
            group,
            status,
            defaults: chat.permissions,
            restriction: chat.restriction(),
            now,
            voice_refused_by,
        }
    }

    fn refused_by_user(&self, kind: SendKind) -> bool {
        self.voice_refused_by.is_some()
            && matches!(kind, SendKind::VoiceMessages | SendKind::VideoMessages)
    }

    /// `lng_restricted_send_voice_messages` / `_video_messages`: the user's
    /// own refusal of `kind`.
    fn user_refusal(&self, kind: SendKind) -> Option<String> {
        let user = self.voice_refused_by.as_deref()?;
        let key = match kind {
            SendKind::VoiceMessages => keys::RESTRICTED_SEND_VOICE_MESSAGES,
            SendKind::VideoMessages => keys::RESTRICTED_SEND_VIDEO_MESSAGES,
            _ => return None,
        };
        Some(tr_with(key, &[("user", user)]))
    }

    fn personal(&self) -> Option<&MemberRestriction> {
        // A date in the past means the restriction is over even if the
        // server has not told us yet.
        self.restriction
            .as_ref()
            .filter(|r| r.until_date == 0 || i64::from(r.until_date) > self.now)
    }

    pub fn exempt(&self) -> bool {
        !self.group
            || matches!(
                self.status,
                Some(ChannelMemberStatus::Creator | ChannelMemberStatus::Administrator)
            )
    }

    fn denied_for_everyone(&self, kind: SendKind) -> bool {
        self.defaults
            .as_ref()
            .is_some_and(|defaults| !kind.granted_by(defaults))
    }

    fn denied_for_me(&self, kind: SendKind) -> bool {
        self.personal()
            .is_some_and(|restriction| !kind.granted_by(&restriction.permissions))
    }

    /// `Data::CanSend` for one kind.
    pub fn allows(&self, kind: SendKind) -> bool {
        !self.refused_by_user(kind)
            && (self.exempt() || !(self.denied_for_everyone(kind) || self.denied_for_me(kind)))
    }

    /// `Data::CanSendAnyOf(thread, FilesSendRestrictions())`: at least one
    /// of photos, videos, music or files may be sent, so a file is worth
    /// offering to this chat.
    pub fn allows_any_file(&self) -> bool {
        [
            SendKind::Photos,
            SendKind::Videos,
            SendKind::Music,
            SendKind::Files,
        ]
        .into_iter()
        .any(|kind| self.allows(kind))
    }

    /// `!Data::CanSendAnyOf(all but polls)`: nothing can be sent at all, so
    /// the composer gives way to the sentence.
    pub fn blocks_everything(&self) -> bool {
        !self.exempt()
            && SendKind::ALL
                .iter()
                .filter(|kind| **kind != SendKind::Polls)
                .all(|kind| !self.allows(*kind))
    }

    /// `Data::RestrictionError`: why `kind` is refused, or `None` when it
    /// is allowed. `until_text` formats a restriction's end date.
    pub fn denial(&self, kind: SendKind, until_text: &dyn Fn(i32) -> String) -> Option<String> {
        if let Some(refusal) = self.user_refusal(kind) {
            return Some(refusal);
        }
        if self.allows(kind) {
            return None;
        }
        let everyone = self.denied_for_everyone(kind);
        if !everyone
            && let Some(restriction) = self.personal()
            && restriction.until_date > 0
            && i64::from(restriction.until_date) - self.now <= FOREVER_SECS
        {
            return Some(until_sentence(kind, &until_text(restriction.until_date)));
        }
        Some(
            if everyone {
                everyone_sentence(kind)
            } else {
                personal_sentence(kind)
            }
            .to_string(),
        )
    }

    /// The sentence that replaces the composer, if nothing can be sent
    /// (`HistoryWidget::computeSendRestriction`).
    pub fn composer_block(&self, until_text: &dyn Fn(i32) -> String) -> Option<String> {
        self.blocks_everything()
            .then(|| self.denial(SendKind::Message, until_text))
            .flatten()
    }

    /// The first refusal among the kinds an attachment list needs
    /// (`Data::FileRestrictionError`).
    pub fn attachment_denial(
        &self,
        kinds: impl IntoIterator<Item = AttachmentKind>,
        until_text: &dyn Fn(i32) -> String,
    ) -> Option<String> {
        kinds
            .into_iter()
            .find_map(|kind| self.denial(SendKind::of_attachment(kind), until_text))
    }
}

/// `lng_restricted_send_*_all`: everyone is restricted.
fn everyone_sentence(kind: SendKind) -> &'static str {
    match kind {
        SendKind::Message => "Sending messages is not allowed in this group.",
        SendKind::Photos => "Sending photos isn't allowed in this group.",
        SendKind::Videos => "Sending videos isn't allowed in this group.",
        SendKind::Music => "Sending music isn't allowed in this group.",
        SendKind::Files => "Sending files isn't allowed in this group.",
        SendKind::VoiceMessages => "Sending voice messages isn't allowed in this group.",
        SendKind::VideoMessages => "Sending video messages isn't allowed in this group.",
        SendKind::Stickers => "Stickers aren\u{2019}t allowed in this group.",
        SendKind::Gifs => "Sending GIFs isn't allowed in this group.",
        SendKind::Inline => "Sending inline content isn't allowed in this group.",
        SendKind::Polls => "Sorry, sending polls is not allowed in this group.",
    }
}

/// `lng_restricted_send_*`: only this member is restricted.
fn personal_sentence(kind: SendKind) -> &'static str {
    match kind {
        SendKind::Message => {
            "The admins of this group have restricted your ability to send messages."
        }
        SendKind::Photos => "The admins of this group restricted you from sending photos here.",
        SendKind::Videos => "The admins of this group restricted you from sending videos here.",
        SendKind::Music => "The admins of this group restricted you from sending music here.",
        SendKind::Files => "The admins of this group restricted you from sending files here.",
        SendKind::VoiceMessages => {
            "The admins of this group restricted you from sending voice messages here."
        }
        SendKind::VideoMessages => {
            "The admins of this group restricted you from sending video messages here."
        }
        SendKind::Stickers => {
            "The admins of this group have restricted your ability to send stickers."
        }
        SendKind::Gifs => "The admins of this group have restricted your ability to send GIFs.",
        SendKind::Inline => {
            "The admins of this group have restricted your ability to send inline content."
        }
        SendKind::Polls => "The admins of this group have restricted your ability to send polls.",
    }
}

/// `lng_restricted_send_*_until`: restricted until `when`.
fn until_sentence(kind: SendKind, when: &str) -> String {
    match kind {
        SendKind::Message => {
            format!(
                "The admins of this group have restricted you from sending messages until {when}."
            )
        }
        SendKind::Photos => {
            format!(
                "The admins of this group restricted you from sending photos here until {when}."
            )
        }
        SendKind::Videos => {
            format!(
                "The admins of this group restricted you from sending videos here until {when}."
            )
        }
        SendKind::Music => {
            format!("The admins of this group restricted you from sending music here until {when}.")
        }
        SendKind::Files => {
            format!("The admins of this group restricted you from sending files here until {when}.")
        }
        SendKind::VoiceMessages => format!(
            "The admins of this group restricted you from sending voice messages here until {when}."
        ),
        SendKind::VideoMessages => format!(
            "The admins of this group restricted you from sending video messages here until {when}."
        ),
        SendKind::Stickers => format!(
            "The admins of this group have restricted your ability to send stickers until {when}."
        ),
        SendKind::Gifs => format!(
            "The admins of this group have restricted your ability to send GIFs until {when}."
        ),
        SendKind::Inline => format!(
            "The admins of this group have restricted your ability to send inline content until {when}."
        ),
        SendKind::Polls => format!(
            "The admins of this group have restricted your ability to send polls until {when}."
        ),
    }
}

impl Session {
    /// The chat's kind takes polls at all (tdesktop
    /// `PeerData::canCreatePolls`; schema `inputMessagePoll`): groups,
    /// channels, bots and Saved Messages. Never a person, a secret chat or
    /// a channel's direct messages.
    pub fn chat_takes_polls(&self, chat: &ChatSummary) -> bool {
        match chat.kind {
            // Oneself and bots, but not the service accounts (tdesktop
            // `canCreatePolls`: support, Replies, verification codes).
            ChatKind::Private { user_id } => {
                Some(user_id.0) == self.my_user_id
                    || (self.is_bot_user(user_id.0)
                        && !self.user(user_id.0).is_some_and(|user| user.is_support)
                        && self.users_state.replies_bot_chat_id != Some(chat.id.0)
                        && user_id.0 != VERIFICATION_CODES_USER_ID)
            }
            ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. } => {
                self.direct_messages_role(chat.id).is_none()
            }
            ChatKind::Secret { .. } | ChatKind::Unknown => false,
        }
    }

    /// A message to `chat` can wait for the person to come online: a person
    /// whose last seen shows, not oneself, a bot or the Telegram
    /// notifications account.
    pub fn chat_takes_send_when_online(&self, chat: &ChatSummary) -> bool {
        let ChatKind::Private { user_id } = chat.kind else {
            return false;
        };
        !self.is_saved_messages(chat.id)
            && self.paid_send_price(chat.id) == 0
            && !self.is_bot_user(user_id.0)
            && user_id.0 != crate::ton_wallet::SERVICE_NOTIFICATIONS_CHAT_ID
            && self.user(user_id.0).is_none_or(|user| {
                matches!(
                    user.status,
                    UserStatusKind::Online | UserStatusKind::Offline { .. }
                )
            })
    }

    /// Media that disappears once seen (a self-destruct timer, a voice
    /// message heard once) goes to another person only: not oneself or a
    /// bot (tdesktop `setTTLFilter`, `SendFilesBox`).
    pub fn chat_takes_once_media(&self, chat: &ChatSummary) -> bool {
        matches!(chat.kind, ChatKind::Private { user_id }
            if !self.is_saved_messages(chat.id) && !self.is_bot_user(user_id.0))
    }

    /// Messages can be scheduled: not in a secret chat, a channel's direct
    /// messages or a chat that charges per message (schema
    /// `messageSendOptions.scheduling_state`).
    pub fn chat_takes_scheduled(&self, chat: &ChatSummary) -> bool {
        !matches!(chat.kind, ChatKind::Secret { .. })
            && self.direct_messages_role(chat.id).is_none()
            && self.paid_send_price(chat.id) == 0
    }

    /// The viewer's rights let them send a poll or checklist in `chat`; the
    /// group's default rights do not bind its owner and admins.
    pub fn may_send_polls(&self, chat: &ChatSummary) -> bool {
        SendRights::for_chat(self, chat, crate::local_time::now_unix()).allows(SendKind::Polls)
    }

    /// Whether "Checklist" is offered in `chat`
    /// (tdesktop `PeerData::canCreateTodoLists`).
    pub fn chat_takes_checklists(&self, chat: &ChatSummary) -> bool {
        chat.can_post()
            && self.direct_messages_role(chat.id).is_none()
            && crate::checklist::can_create_checklist(
                chat,
                self.my_is_premium(),
                self.may_send_polls(chat),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn when(unix: i32) -> String {
        format!("T{unix}")
    }

    fn rights() -> SendRights {
        SendRights {
            group: true,
            status: Some(ChannelMemberStatus::Member),
            defaults: Some(ChatPermissions::all()),
            restriction: None,
            now: NOW,
            voice_refused_by: None,
        }
    }

    fn only(keep: impl FnOnce(&mut ChatPermissions)) -> ChatPermissions {
        let mut none = ChatPermissions::default();
        keep(&mut none);
        none
    }

    #[test]
    fn unrestricted_members_can_send_everything() {
        let r = rights();
        assert!(SendKind::ALL.iter().all(|kind| r.allows(*kind)));
        assert!(!r.blocks_everything());
        assert_eq!(r.composer_block(&when), None);
    }

    #[test]
    fn unknown_defaults_never_block() {
        let r = SendRights {
            defaults: None,
            ..rights()
        };
        assert!(SendKind::ALL.iter().all(|kind| r.allows(*kind)));
    }

    #[test]
    fn administrators_and_private_chats_are_exempt() {
        for status in [
            ChannelMemberStatus::Creator,
            ChannelMemberStatus::Administrator,
        ] {
            let r = SendRights {
                status: Some(status),
                defaults: Some(ChatPermissions::default()),
                ..rights()
            };
            assert!(
                SendKind::ALL.iter().all(|kind| r.allows(*kind)),
                "{status:?}"
            );
        }
        let private = SendRights {
            group: false,
            defaults: Some(ChatPermissions::default()),
            ..rights()
        };
        assert!(private.allows(SendKind::Photos));
    }

    #[test]
    fn default_restrictions_use_the_everyone_wording() {
        let r = SendRights {
            defaults: Some(only(|p| {
                p.can_send_basic_messages = true;
                p.can_send_other_messages = true;
            })),
            ..rights()
        };
        assert_eq!(
            r.denial(SendKind::Photos, &when).as_deref(),
            Some("Sending photos isn't allowed in this group.")
        );
        assert_eq!(r.denial(SendKind::Message, &when), None);
        assert_eq!(
            r.denial(SendKind::Polls, &when).as_deref(),
            Some("Sorry, sending polls is not allowed in this group.")
        );
        assert!(!r.blocks_everything());
    }

    #[test]
    fn a_personal_restriction_uses_the_admins_wording() {
        let r = SendRights {
            status: Some(ChannelMemberStatus::Restricted),
            restriction: Some(MemberRestriction {
                until_date: 0,
                permissions: only(|p| p.can_send_basic_messages = true),
            }),
            ..rights()
        };
        assert_eq!(r.denial(SendKind::Message, &when), None);
        assert_eq!(
            r.denial(SendKind::VoiceMessages, &when).as_deref(),
            Some("The admins of this group restricted you from sending voice messages here.")
        );
        assert_eq!(
            r.denial(SendKind::Stickers, &when).as_deref(),
            Some("The admins of this group have restricted your ability to send stickers.")
        );
    }

    #[test]
    fn a_temporary_restriction_names_the_end_date() {
        let until = (NOW + 3600) as i32;
        let r = SendRights {
            status: Some(ChannelMemberStatus::Restricted),
            restriction: Some(MemberRestriction {
                until_date: until,
                permissions: ChatPermissions::default(),
            }),
            ..rights()
        };
        assert_eq!(
            r.denial(SendKind::Message, &when),
            Some(format!(
                "The admins of this group have restricted you from sending messages until T{until}."
            ))
        );
        assert_eq!(
            r.composer_block(&when),
            r.denial(SendKind::Message, &when),
            "everything denied: the sentence replaces the composer"
        );
    }

    #[test]
    fn a_distant_or_zero_end_date_is_permanent() {
        for until in [0, (NOW + 400 * 24 * 3600) as i32] {
            let r = SendRights {
                restriction: Some(MemberRestriction {
                    until_date: until,
                    permissions: ChatPermissions::default(),
                }),
                ..rights()
            };
            assert_eq!(
                r.denial(SendKind::Message, &when).as_deref(),
                Some("The admins of this group have restricted your ability to send messages."),
                "until {until}"
            );
        }
    }

    #[test]
    fn an_expired_restriction_no_longer_applies() {
        let r = SendRights {
            restriction: Some(MemberRestriction {
                until_date: (NOW - 5) as i32,
                permissions: ChatPermissions::default(),
            }),
            ..rights()
        };
        assert!(SendKind::ALL.iter().all(|kind| r.allows(*kind)));
        assert!(!r.blocks_everything());
    }

    #[test]
    fn everyone_wording_wins_over_a_personal_date() {
        let r = SendRights {
            defaults: Some(ChatPermissions::default()),
            restriction: Some(MemberRestriction {
                until_date: (NOW + 60) as i32,
                permissions: ChatPermissions::default(),
            }),
            ..rights()
        };
        assert_eq!(
            r.composer_block(&when).as_deref(),
            Some("Sending messages is not allowed in this group.")
        );
    }

    #[test]
    fn polls_alone_do_not_keep_the_composer() {
        let r = SendRights {
            defaults: Some(only(|p| p.can_send_polls = true)),
            ..rights()
        };
        assert!(r.blocks_everything());
        // Any one kind besides polls keeps it.
        let r = SendRights {
            defaults: Some(only(|p| p.can_send_documents = true)),
            ..rights()
        };
        assert!(!r.blocks_everything());
    }

    #[test]
    fn both_the_defaults_and_the_member_must_allow() {
        let r = SendRights {
            defaults: Some(only(|p| p.can_send_photos = true)),
            restriction: Some(MemberRestriction {
                until_date: 0,
                permissions: only(|p| p.can_send_videos = true),
            }),
            ..rights()
        };
        assert!(!r.allows(SendKind::Photos));
        assert!(!r.allows(SendKind::Videos));
    }

    #[test]
    fn attachments_map_to_the_kind_they_are_sent_as() {
        let r = SendRights {
            defaults: Some(only(|p| p.can_send_photos = true)),
            ..rights()
        };
        assert_eq!(r.attachment_denial([AttachmentKind::Photo], &when), None);
        assert_eq!(
            r.attachment_denial([AttachmentKind::Photo, AttachmentKind::Video], &when)
                .as_deref(),
            Some("Sending videos isn't allowed in this group.")
        );
        assert_eq!(
            r.attachment_denial([AttachmentKind::Document], &when)
                .as_deref(),
            Some("Sending files isn't allowed in this group.")
        );
        assert_eq!(
            r.attachment_denial([AttachmentKind::VideoNote], &when)
                .as_deref(),
            Some("Sending video messages isn't allowed in this group.")
        );
    }

    #[test]
    fn a_user_who_refuses_voice_notes_refuses_both_kinds_by_name() {
        let r = SendRights {
            group: false,
            status: None,
            defaults: Some(ChatPermissions::all()),
            voice_refused_by: Some("Ada Lovelace".into()),
            ..rights()
        };
        assert_eq!(
            r.denial(SendKind::VoiceMessages, &when).as_deref(),
            Some("Ada Lovelace doesn't accept voice messages.")
        );
        assert_eq!(
            r.denial(SendKind::VideoMessages, &when).as_deref(),
            Some("Ada Lovelace doesn't accept video messages.")
        );
        assert_eq!(
            r.attachment_denial([AttachmentKind::VideoNote], &when)
                .as_deref(),
            Some("Ada Lovelace doesn't accept video messages.")
        );
        for kind in SendKind::ALL {
            let refused = matches!(kind, SendKind::VoiceMessages | SendKind::VideoMessages);
            assert_eq!(r.allows(kind), !refused, "{kind:?}");
        }
        assert!(!r.blocks_everything());
        assert_eq!(r.composer_block(&when), None);
        assert!(r.allows_any_file());
    }

    #[test]
    fn files_are_offered_while_any_file_kind_is_allowed() {
        assert!(rights().allows_any_file());
        let mut some = rights();
        some.defaults = Some(only(|p| p.can_send_audios = true));
        assert!(some.allows_any_file());
        let mut none = rights();
        none.defaults = Some(only(|p| p.can_send_basic_messages = true));
        assert!(!none.allows_any_file());
    }
}
