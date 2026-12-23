use super::*;
use crate::ids::{ChatId, MessageId, UserId};
use serde_json::Value;

/// `messageSenderUser` / `messageSenderChat` (TDLib 1.8.67).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageSender {
    User { user_id: i64 },
    Chat { chat_id: i64 },
}

/// `chatMessageSender` (TDLib 1.8.67, schema line 2842): one identity the
/// user may post as; `needs_premium` entries are shown but locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvailableMessageSender {
    pub sender: MessageSender,
    pub needs_premium: bool,
}

/// `message.forward_info.origin` (TDLib 1.8.67 `MessageOrigin`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageOrigin {
    User {
        user_id: UserId,
    },
    HiddenUser {
        sender_name: String,
    },
    Chat {
        chat_id: ChatId,
        author_signature: String,
    },
    Channel {
        chat_id: ChatId,
        message_id: MessageId,
        author_signature: String,
    },
}

/// `message.import_info` (`messageImportInfo`): a message imported from
/// another messenger, with the original sender's name and send date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageImportInfo {
    pub sender_name: String,
    pub date: i32,
}

/// Header/footer facts of a message that are not content: when it was
/// last edited, the inline bot it was sent through and its import origin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageExtras {
    /// `message.edit_date` (0 when never edited).
    pub edit_date: i32,
    /// `message.via_bot_user_id` (0 when not sent through a bot).
    pub via_bot_user_id: i64,
    /// `message.import_info`.
    pub import_info: Option<MessageImportInfo>,
    /// `message.fact_check` (`factCheck`, TDLib 1.8.68 schema line 3418);
    /// `None` when the message has none.
    pub fact_check: Option<FactCheck>,
    /// `message.effect_id` (int64): the animated effect the sender added
    /// when sending (private chats); 0 for none.
    pub effect_id: i64,
    /// `message.suggested_post_info`: the offer of a suggested post in a
    /// channel's direct messages; `None` for a plain message.
    pub suggested_post: Option<crate::suggested_posts::SuggestedPostInfo>,
    /// `message.is_paid_star_suggested_post` or
    /// `is_paid_gram_suggested_post`: a published post someone paid for.
    pub paid_suggested_post: Option<PaidSuggestedPost>,
    /// Schema `message.topic_id` (TDLib 1.8.67, line 3165): where the
    /// message sits, when it sits in a topic Quill models.
    pub topic: Option<MessageTopic>,
    /// `message.summary_language_code`: the language TDLib can summarize
    /// the message in (`summarizeMessage`); `None` when no summary is
    /// offered.
    pub summary_language: Option<String>,
    /// `message.unread_reactions`: what was added to it and not seen yet.
    pub unread_reactions: Vec<crate::telegram::envelope::ReactionType>,
}

/// `messageTopic*` (TDLib 1.8.67, lines 3001–3010).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageTopic {
    /// `messageTopicForum`: the `forum_topic_id` a reply goes to. Parity
    /// slice 4 routes topic messages into the topic's history.
    Forum(i32),
    /// `messageTopicThread`: the `message_thread_id` of a comment / reply
    /// thread.
    Thread(i64),
    /// `messageTopicDirectMessages`: `direct_messages_chat_topic_id` (schema
    /// line 3317). A reply to a suggestion goes to the same topic.
    DirectMessages(i64),
    /// `messageTopicSavedMessages`: the Saved Messages sublist.
    SavedMessages(i64),
}

impl ParsedMessage {
    /// The forum topic the message sits in (`None` for every other topic
    /// and outside topics).
    pub fn topic_id(&self) -> Option<i32> {
        self.extras.forum_topic_id()
    }

    /// The comment / reply thread it sits in.
    pub fn thread_id(&self) -> Option<i64> {
        self.extras.thread_id()
    }
}

impl MessageExtras {
    /// The forum topic a reply to this message goes to.
    pub fn forum_topic_id(&self) -> Option<i32> {
        match self.topic {
            Some(MessageTopic::Forum(id)) => Some(id),
            _ => None,
        }
    }

    /// The `message_thread_id` of the comment / reply thread it sits in.
    pub fn thread_id(&self) -> Option<i64> {
        match self.topic {
            Some(MessageTopic::Thread(id)) => Some(id),
            _ => None,
        }
    }

    /// The direct messages topic; 0 for a message outside one.
    pub fn direct_messages_topic_id(&self) -> i64 {
        match self.topic {
            Some(MessageTopic::DirectMessages(id)) => id,
            _ => 0,
        }
    }
}

/// The currency a published suggested post was paid in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaidSuggestedPost {
    Stars,
    Grams,
}

/// `factCheck text:formattedText country_code:string` (TDLib 1.8.68, schema
/// line 3418): the clarification an assigned fact-checking agency attached
/// to a message, and the ISO 3166-1 alpha-2 country it was assigned for.
/// Rendered as the "Fact Check" block under the message (Telegram Desktop
/// `WebPageType::Factcheck`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactCheck {
    pub text: String,
    /// Bold, italic and `t.me` links (the entities TDLib allows here).
    pub entities: Vec<crate::text::TextEntity>,
    pub country_code: String,
}

impl FactCheck {
    /// A fact check with text only (an optimistic local edit before the
    /// `updateMessageFactCheck` echo).
    pub fn plain(text: impl Into<String>, country_code: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            entities: Vec::new(),
            country_code: country_code.into(),
        }
    }
}

/// Typed `messageForwardInfo`. `source` keeps only where the forward was
/// made from (Saved Messages / Replies), as tdesktop's `savedFromPeer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageForwardInfo {
    pub origin: MessageOrigin,
    pub date: i32,
    /// `messageForwardInfo.source`: the chat and message the forward was
    /// made from, when TDLib knows both.
    pub source: Option<(ChatId, MessageId)>,
    /// `messageForwardInfo.public_service_announcement_type` ("" for a
    /// plain forward).
    pub psa_type: String,
}

/// Same-chat / known-chat reply metadata from `message.reply_to`: a reply
/// to a message, or to a story. Unknown `MessageReplyTo` variants are
/// dropped (out of scope).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageReplyTo {
    /// `messageReplyToMessage`.
    Message(ReplyToMessage),
    /// `messageReplyToStory`: the poster's chat and the story.
    Story {
        poster_chat_id: ChatId,
        story_id: i32,
    },
}

/// `messageReplyToMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyToMessage {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    pub quote_text: Option<String>,
    /// Formatting of `quote_text` (`textQuote.text.entities`), which also
    /// covers a quote cut from a rich message.
    pub quote_entities: Vec<crate::text::TextEntity>,
    pub content_preview: Option<String>,
    /// `messageReplyToMessage.origin`: who wrote the replied message when it
    /// sits in another chat or topic (null for same-chat replies).
    pub origin: Option<MessageOrigin>,
    /// `messageReplyToMessage.origin_send_date` (0 for same-chat replies).
    pub origin_send_date: i32,
    /// `messageReplyToMessage.content`: the media of an other-chat reply
    /// (null for same-chat replies and replies without media).
    pub content: Option<Box<MessageContent>>,
}

impl MessageReplyTo {
    fn message(&self) -> Option<&ReplyToMessage> {
        match self {
            Self::Message(reply) => Some(reply),
            Self::Story { .. } => None,
        }
    }

    /// The replied message's chat (0 for the open chat), or the story
    /// poster's chat.
    pub fn chat_id(&self) -> ChatId {
        match self {
            Self::Message(reply) => reply.chat_id,
            Self::Story { poster_chat_id, .. } => *poster_chat_id,
        }
    }

    /// The replied message; `MessageId(0)` for a story.
    pub fn message_id(&self) -> MessageId {
        self.message()
            .map_or(MessageId(0), |reply| reply.message_id)
    }

    /// The replied story; 0 for a message.
    pub fn story_id(&self) -> i32 {
        match self {
            Self::Story { story_id, .. } => *story_id,
            Self::Message(_) => 0,
        }
    }

    pub fn is_story(&self) -> bool {
        matches!(self, Self::Story { .. })
    }

    pub fn quote_text(&self) -> &Option<String> {
        self.message().map_or(&None, |reply| &reply.quote_text)
    }

    pub fn quote_entities(&self) -> &[crate::text::TextEntity] {
        self.message()
            .map_or(&[], |reply| reply.quote_entities.as_slice())
    }

    pub fn content_preview(&self) -> &Option<String> {
        self.message().map_or(&None, |reply| &reply.content_preview)
    }

    pub fn origin(&self) -> &Option<MessageOrigin> {
        self.message().map_or(&None, |reply| &reply.origin)
    }

    pub fn origin_send_date(&self) -> i32 {
        self.message().map_or(0, |reply| reply.origin_send_date)
    }

    pub fn content(&self) -> &Option<Box<MessageContent>> {
        self.message().map_or(&None, |reply| &reply.content)
    }

    pub fn is_same_chat(&self, open_chat: ChatId) -> bool {
        self.chat_id().0 == 0 || self.chat_id() == open_chat
    }

    pub fn target_chat(&self, in_chat: ChatId) -> ChatId {
        let chat = self.chat_id();
        if chat.0 == 0 { in_chat } else { chat }
    }

    pub fn has_quote(&self) -> bool {
        self.quote_text()
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty())
    }
}

/// M1: `messageSchedulingState` (TDLib 1.8.67, `schema/td_api.tl:5902` /
/// `:5905`); `message.scheduling_state` is null when not scheduled
/// (schema line 3124).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageSchedulingState {
    /// `repeat_period` is in seconds, zero when the message is not repeated.
    SendAtDate {
        send_date: i32,
        repeat_period: i32,
    },
    SendWhenOnline,
}

pub(crate) fn parse_message_scheduling_state(
    value: Option<&Value>,
) -> Option<MessageSchedulingState> {
    let value = value?;
    if value.is_null() {
        return None;
    }
    match value.get("@type").and_then(Value::as_str) {
        Some("messageSchedulingStateSendAtDate") => Some(MessageSchedulingState::SendAtDate {
            send_date: value
                .get("send_date")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .sat_i32(),
            repeat_period: value
                .get("repeat_period")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .sat_i32(),
        }),
        Some("messageSchedulingStateSendWhenOnline") => {
            Some(MessageSchedulingState::SendWhenOnline)
        }
        _ => None,
    }
}

/// `message.sending_state` (schema line 3034): the chat list shows a clock
/// while a message is sending and a red mark when it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MessageSendState {
    /// No sending state: delivered (or incoming).
    #[default]
    Sent,
    /// `messageSendingStatePending`.
    Pending,
    /// `messageSendingStateFailed`.
    Failed {
        /// M1 fix-up: `message.sending_state.can_retry` (TDLib 1.8.67,
        /// lines 3038 / 5896) — `true` means the failed send may be
        /// retried via `resendMessages`; the reducer gates the retry
        /// affordance on this instead of offering it on every
        /// `updateMessageSendFailed`.
        can_retry: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMessage {
    pub sender: Option<MessageSender>,
    pub id: MessageId,
    pub chat_id: ChatId,
    /// Schema `message.date` (TDLib 1.8.67, line 3165): unix seconds,
    /// server time. Feeds the in-bubble timestamp; 0 when absent.
    pub date: i32,
    pub is_outgoing: bool,
    /// Schema `message.is_pinned` (TDLib 1.8.67).
    pub is_pinned: bool,
    /// Schema `message.media_album_id` (int64). `0` means the message is not in an album.
    pub media_album_id: i64,
    /// Phase D2: schema `message.author_signature` (TDLib 1.8.67, lines
    /// 3155/3165) — "For channel posts and anonymous group messages,
    /// optional author signature". `None` when absent or empty; renders as
    /// the small signature line under the post (suppressed under
    /// forwarded-message headers, which already attribute it).
    pub author_signature: Option<String>,
    /// M1: `message.scheduling_state` (TDLib 1.8.67, lines 3124 / 3165).
    /// `Some` only on scheduled sends; the UI's scheduled list reads the
    /// planned time from here.
    pub scheduling_state: Option<MessageSchedulingState>,
    /// `message.sending_state` kind; see [`MessageSendState`].
    pub send_state: MessageSendState,
    pub content: MessageContent,
    /// M2: `message.ephemeral_content` (TDLib 1.8.67, `schema/td_api.tl`
    /// lines 3161/3165) — visible only to the current user; renders
    /// **instead of** the regular content. `None` when absent or null.
    pub ephemeral: Option<EphemeralMessageContent>,
    pub files: Vec<ParsedFile>,
    pub reply_to: Option<MessageReplyTo>,
    pub forward_info: Option<MessageForwardInfo>,
    pub extras: MessageExtras,
    pub interaction_info: Option<MessageInteractionInfo>,
    /// Schema `message.reply_markup` (TDLib 1.8.67). All `replyMarkup*`
    /// constructors (B1); inline keyboards render as the button grid,
    /// `ShowKeyboard` as the custom keyboard above the composer.
    pub reply_markup: Option<ReplyMarkup>,
    /// Phase B3: `message.self_destruct_type` / `message.self_destruct_in`
    /// (TDLib 1.8.67, `schema/td_api.tl:3146`–`:3147` / `:3165`).
    /// `messageSelfDestructTypeTimer` (line 5915) /
    /// `messageSelfDestructTypeImmediately` (line 5918); unknown future
    /// variants degrade to `None` (message renders without a timer badge).
    pub self_destruct: Option<MessageSelfDestruct>,
    /// Phase B4: `message.auto_delete_in` (TDLib 1.8.67,
    /// `schema/td_api.tl:3148` / `:3165`) — seconds left before the
    /// chat's `message_auto_delete_time` setting deletes this message;
    /// `None` when never. Renders as a countdown chip on the row; the
    /// row itself leaves via `updateDeleteMessages`.
    pub auto_delete: Option<MessageAutoDelete>,
}

/// Phase B3: the configured self-destruct mode of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfDestructKind {
    /// `messageSelfDestructTypeTimer` — destroyed `secs` seconds after the
    /// content was opened (schema 1.8.67 line 5915).
    Timer { secs: i32 },
    /// `messageSelfDestructTypeImmediately` — destroyed once closed after a
    /// single viewing (schema 1.8.67 line 5918).
    Immediately,
}

/// Phase B3: parsed `message.self_destruct_type` + `message.self_destruct_in`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageSelfDestruct {
    pub kind: SelfDestructKind,
    pub clock: SelfDestructClock,
}

/// Where a self-destruct countdown stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfDestructClock {
    /// The destruction isn't scheduled yet (the content hasn't been
    /// opened; schema 1.8.67 line 3147).
    NotOpened,
    /// Latest `message.self_destruct_in`, converted to whole milliseconds
    /// (not `f64` seconds, so `ParsedMessage` / `HistoryMessage` keep their
    /// `Eq` derive), with the local clock (ms) when it was received, for
    /// the local countdown decay (`slow_mode_delay_expires_in` pattern,
    /// Phase A1). TDLib emits `updateDeleteMessages` when the timer fires,
    /// so the row disappears through the normal delete path.
    Counting {
        expires_in_ms: i64,
        fetched_at_ms: u64,
    },
}

impl SelfDestructClock {
    /// A countdown of `expires_in_ms` received at `fetched_at_ms`; zero or
    /// less is not scheduled.
    pub fn from_ms(expires_in_ms: i64, fetched_at_ms: u64) -> Self {
        if expires_in_ms > 0 {
            Self::Counting {
                expires_in_ms,
                fetched_at_ms,
            }
        } else {
            Self::NotOpened
        }
    }
}

impl MessageSelfDestruct {
    /// Milliseconds left when the countdown was received; 0 before the
    /// content is opened.
    pub fn expires_in_ms(&self) -> i64 {
        match self.clock {
            SelfDestructClock::NotOpened => 0,
            SelfDestructClock::Counting { expires_in_ms, .. } => expires_in_ms,
        }
    }

    /// When the countdown was received (local ms); 0 before the content is
    /// opened.
    pub fn fetched_at_ms(&self) -> u64 {
        match self.clock {
            SelfDestructClock::NotOpened => 0,
            SelfDestructClock::Counting { fetched_at_ms, .. } => fetched_at_ms,
        }
    }

    /// Whether the destruction is scheduled.
    pub fn is_counting(&self) -> bool {
        matches!(self.clock, SelfDestructClock::Counting { .. })
    }

    /// Locally decayed whole seconds left, or `None` when destruction isn't
    /// scheduled yet. The value keeps decaying to 0 (the row stays until
    /// TDLib's `updateDeleteMessages` removes it).
    pub fn remaining_secs(&self, now_ms: u64) -> Option<u64> {
        let SelfDestructClock::Counting {
            expires_in_ms,
            fetched_at_ms,
        } = self.clock
        else {
            return None;
        };
        let elapsed_ms = i64::try_from(now_ms.saturating_sub(fetched_at_ms)).unwrap_or(i64::MAX);
        let remaining_ms = expires_in_ms.saturating_sub(elapsed_ms);
        Some(if remaining_ms > 0 {
            (remaining_ms.saturating_add(999) / 1000) as u64
        } else {
            0
        })
    }

    /// Timer badge for media rows: "⏱ view once" / "⏱ 60s" (not scheduled
    /// yet) / "⏱ 42s left" (scheduled).
    pub fn badge_label(&self, now_ms: u64) -> String {
        match self.kind {
            SelfDestructKind::Immediately => "⏱ view once".to_string(),
            SelfDestructKind::Timer { secs } => match self.remaining_secs(now_ms) {
                Some(left) => format!("⏱ {left}s left"),
                None => format!("⏱ {secs}s"),
            },
        }
    }
}

pub(crate) fn now_ms() -> u64 {
    crate::clock::SystemTime::now()
        .duration_since(crate::clock::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Parse `message.self_destruct_type` + `message.self_destruct_in` (schema
/// 1.8.67 lines 3146–3147 / 3165 / 5915 / 5918). `self_destruct_in` arrives
/// as a double (seconds, possibly fractional); non-finite or negative
/// values are treated as unscheduled.
pub(crate) fn parse_self_destruct(
    type_value: Option<&Value>,
    in_value: Option<&Value>,
) -> Option<MessageSelfDestruct> {
    let type_value = type_value?;
    if type_value.is_null() {
        return None;
    }
    let kind = match type_value.get("@type").and_then(Value::as_str) {
        Some("messageSelfDestructTypeTimer") => SelfDestructKind::Timer {
            secs: type_value
                .get("self_destruct_time")
                .and_then(Value::as_i64)
                .map(|s| s.clamp(0, i32::MAX as i64) as i32)
                .unwrap_or(0),
        },
        Some("messageSelfDestructTypeImmediately") => SelfDestructKind::Immediately,
        _ => return None,
    };
    let expires_in_ms = in_value
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| (v * 1000.0).round() as i64)
        .unwrap_or(0);
    Some(MessageSelfDestruct {
        kind,
        clock: SelfDestructClock::from_ms(expires_in_ms, now_ms()),
    })
}

/// Phase B4: parsed `message.auto_delete_in` (schema 1.8.67, lines
/// 3148 / 3165) — "Time left before the message will be automatically
/// deleted by message_auto_delete_time setting of the chat, in seconds;
/// 0 if never". Arrives as a double (seconds, possibly fractional);
/// non-finite or negative values degrade to `None` (the row renders
/// without a countdown). TDLib removes the row via `updateDeleteMessages`
/// when it fires — no special deletion code. Whole milliseconds (not
/// `f64`) so the struct keeps the `Eq` derive that `ParsedMessage` /
/// `HistoryMessage` require.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageAutoDelete {
    pub expires_in_ms: i64,
    /// Local clock (ms) when `expires_in_ms` was received, for the local
    /// countdown decay (same pattern as `MessageSelfDestruct`, Phase B3).
    pub fetched_at_ms: u64,
}

impl MessageAutoDelete {
    /// Locally decayed whole seconds left. The value keeps decaying to 0
    /// (the row stays until TDLib's `updateDeleteMessages` removes it).
    pub fn remaining_secs(&self, now_ms: u64) -> u64 {
        let elapsed_ms =
            i64::try_from(now_ms.saturating_sub(self.fetched_at_ms)).unwrap_or(i64::MAX);
        let remaining_ms = self.expires_in_ms.saturating_sub(elapsed_ms);
        if remaining_ms > 0 {
            (remaining_ms.saturating_add(999) / 1000) as u64
        } else {
            0
        }
    }

    /// Countdown chip label for message rows, e.g. "🗑 59m left".
    pub fn chip_label(&self, now_ms: u64) -> String {
        format!(
            "🗑 {} left",
            format_countdown_secs(self.remaining_secs(now_ms))
        )
    }
}

/// Compact duration for countdown labels: 45 → "45s", 90 → "2m",
/// 3600 → "1h", 90000 → "1d". Rounds up like the self-destruct badge.
pub fn format_countdown_secs(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs.div_ceil(60))
    } else if secs < 86400 {
        format!("{}h", secs.div_ceil(3600))
    } else {
        format!("{}d", secs.div_ceil(86400))
    }
}

/// Phase B4: compact label for a chat-level TTL setting in seconds —
/// "5s" / "30s" / "1m" / "1h" / "1d" / "7d" for the values the picker
/// offers, exact units for arbitrary values other clients may set
/// (90 → "2m" would be wrong; 90s → "90s"). Picks the largest unit that
/// divides the value evenly.
pub fn format_ttl_setting(secs: i32) -> String {
    if secs <= 0 {
        return "Off".to_string();
    }
    if secs % 86400 == 0 {
        format!("{}d", secs / 86400)
    } else if secs % 3600 == 0 {
        format!("{}h", secs / 3600)
    } else if secs % 60 == 0 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

/// Phase B4: service-row label for `messageChatSetMessageAutoDeleteTime`
/// (schema 1.8.67, line 5387). `secret` selects the official wording:
/// "Self-destruct timer" in secret chats, "Auto-delete timer" elsewhere.
pub fn chat_ttl_service_label(secs: i32, secret: bool) -> String {
    let noun = if secret {
        "Self-destruct timer"
    } else {
        "Auto-delete timer"
    };
    if secs > 0 {
        format!("{noun} set to {}", format_ttl_setting(secs))
    } else {
        format!("{noun} turned off")
    }
}

/// Parse `message.auto_delete_in` (schema 1.8.67, lines 3148 / 3165).
/// `None` when the field is absent, null, or 0 (never auto-deleted);
/// garbage degrades to `None`.
pub(crate) fn parse_auto_delete_in(value: Option<&Value>) -> Option<MessageAutoDelete> {
    let secs = value?.as_f64()?;
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    Some(MessageAutoDelete {
        expires_in_ms: (secs * 1000.0).round() as i64,
        fetched_at_ms: now_ms(),
    })
}

/// Slice G2: one parsed `welcomeMessage` (TDLib 1.8.67, line 6839:
/// `welcomeMessage id:int32 content:MessageContent = WelcomeMessage`).
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedWelcomeMessage {
    pub id: i32,
    pub content: MessageContent,
}

pub(crate) fn parse_welcome_message(value: &Value) -> Option<ParsedWelcomeMessage> {
    let id = value.get("id")?.as_i64()?.sat_i32();
    let (content, _) = parse_content(value.get("content"));
    Some(ParsedWelcomeMessage { id, content })
}

pub(crate) fn parse_message_sender(value: Option<&Value>) -> Result<MessageSender, ParseError> {
    let value = value.ok_or(ParseError::MissingField)?;
    match value.get("@type").and_then(Value::as_str) {
        Some("messageSenderUser") => Ok(MessageSender::User {
            user_id: int53(value.get("user_id"))?,
        }),
        Some("messageSenderChat") => Ok(MessageSender::Chat {
            chat_id: int53(value.get("chat_id"))?,
        }),
        _ => Err(ParseError::MissingField),
    }
}

pub(crate) fn parse_message(value: &Value) -> Result<ParsedMessage, ParseError> {
    let (content, files) = parse_content(value.get("content"));
    Ok(ParsedMessage {
        sender: parse_message_sender(value.get("sender_id")).ok(),
        id: MessageId(int53(value.get("id"))?),
        chat_id: ChatId(int53(value.get("chat_id"))?),
        date: value
            .get("date")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .sat_i32(),
        is_outgoing: value
            .get("is_outgoing")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        is_pinned: value
            .get("is_pinned")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        media_album_id: int64(value.get("media_album_id")).unwrap_or(0),
        // Phase D2: `message.author_signature` (TDLib 1.8.67, lines
        // 3155/3165). Empty or absent → `None`.
        author_signature: Some(json_name_str(value, "author_signature")).filter(|s| !s.is_empty()),
        content,
        ephemeral: parse_ephemeral_message_content(value.get("ephemeral_content")),
        files,
        reply_to: parse_reply_to(value.get("reply_to")),
        forward_info: parse_forward_info(value.get("forward_info")),
        extras: parse_message_extras(value),
        interaction_info: parse_interaction_info(value.get("interaction_info")),
        reply_markup: parse_reply_markup(value.get("reply_markup")),
        self_destruct: parse_self_destruct(
            value.get("self_destruct_type"),
            value.get("self_destruct_in"),
        ),
        auto_delete: parse_auto_delete_in(value.get("auto_delete_in")),
        scheduling_state: parse_message_scheduling_state(value.get("scheduling_state")),
        // M1 fix-up: `can_retry` lives on `messageSendingStateFailed`
        // only (schema 1.8.67 line 5896); absent everywhere else.
        send_state: match value
            .get("sending_state")
            .and_then(|s| s.get("@type"))
            .and_then(Value::as_str)
        {
            Some("messageSendingStatePending") => MessageSendState::Pending,
            Some("messageSendingStateFailed") => MessageSendState::Failed {
                can_retry: value
                    .get("sending_state")
                    .and_then(|s| s.get("can_retry"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
            _ => MessageSendState::Sent,
        },
    })
}

/// Parity slice 4: `message.topic_id` (TDLib 1.8.67, lines 3001–3010).
/// Returns the `forum_topic_id` for `messageTopicForum`; every other
/// variant (thread, direct messages, saved messages) and a missing/null
/// field map to `None` — Quill only models forum topics.
pub(crate) fn parse_message_topic(value: Option<&Value>) -> Option<i32> {
    let value = value?;
    if value.is_null() {
        return None;
    }
    match value.get("@type").and_then(Value::as_str) {
        Some("messageTopicForum") => value
            .get("forum_topic_id")
            .and_then(Value::as_i64)
            .map(|id| id.sat_i32()),
        _ => None,
    }
}

/// `message.topic_id` as a [`MessageTopic`]; saved-messages topics, a
/// missing field and null map to `None`.
pub(crate) fn parse_topic(value: Option<&Value>) -> Option<MessageTopic> {
    let value = value?;
    if let Some(id) = parse_message_topic(Some(value)) {
        return Some(MessageTopic::Forum(id));
    }
    if let Some(id) = parse_message_thread_topic(Some(value)) {
        return Some(MessageTopic::Thread(id));
    }
    match value.get("@type").and_then(Value::as_str) {
        Some("messageTopicDirectMessages") => Some(MessageTopic::DirectMessages(int53_or_zero(
            value.get("direct_messages_chat_topic_id"),
        ))),
        Some("messageTopicSavedMessages") => Some(MessageTopic::SavedMessages(int53_or_zero(
            value.get("saved_messages_topic_id"),
        ))),
        _ => None,
    }
}

/// A `factCheck` (null or absent: none). An empty text is no fact check.
pub(crate) fn parse_fact_check(value: Option<&Value>) -> Option<FactCheck> {
    let check = value.filter(|check| !check.is_null())?;
    let text = super::message_content::parse_formatted_text(check.get("text"));
    if text.is_empty() {
        return None;
    }
    let entities = super::message_content::parse_text_entities(&text, check.get("text"));
    Some(FactCheck {
        text,
        entities,
        country_code: check
            .get("country_code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    })
}

pub(crate) fn parse_message_extras(value: &Value) -> MessageExtras {
    MessageExtras {
        edit_date: value
            .get("edit_date")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .sat_i32(),
        via_bot_user_id: int53_or_zero(value.get("via_bot_user_id")),
        topic: parse_topic(value.get("topic_id")),
        effect_id: int64(value.get("effect_id")).unwrap_or(0).max(0),
        fact_check: parse_fact_check(value.get("fact_check")),
        unread_reactions: value
            .get("unread_reactions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(crate::telegram::envelope::message_reactions::parse_unread_reaction)
            .map(|unread| unread.reaction_type)
            .collect(),
        summary_language: value
            .get("summary_language_code")
            .and_then(Value::as_str)
            .filter(|code| !code.is_empty())
            .map(str::to_string),
        suggested_post: crate::suggested_posts::SuggestedPostInfo::parse(
            value.get("suggested_post_info"),
        ),
        paid_suggested_post: if flag(value, "is_paid_star_suggested_post") {
            Some(PaidSuggestedPost::Stars)
        } else if flag(value, "is_paid_gram_suggested_post") {
            Some(PaidSuggestedPost::Grams)
        } else {
            None
        },
        import_info: value
            .get("import_info")
            .filter(|info| info.get("@type").and_then(Value::as_str) == Some("messageImportInfo"))
            .map(|info| MessageImportInfo {
                sender_name: json_name_str(info, "sender_name"),
                date: info
                    .get("date")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .sat_i32(),
            }),
    }
}

fn flag(value: &Value, name: &str) -> bool {
    value.get(name).and_then(Value::as_bool).unwrap_or(false)
}

pub(crate) fn parse_forward_info(value: Option<&Value>) -> Option<MessageForwardInfo> {
    let value = value?;
    if value.is_null() {
        return None;
    }
    match value.get("@type").and_then(Value::as_str) {
        Some("messageForwardInfo") => {
            let origin = parse_message_origin(value.get("origin"))?;
            Some(MessageForwardInfo {
                origin,
                date: value
                    .get("date")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .sat_i32(),
                source: parse_forward_source(value.get("source")),
                psa_type: value
                    .get("public_service_announcement_type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
        }
        _ => None,
    }
}

fn parse_forward_source(value: Option<&Value>) -> Option<(ChatId, MessageId)> {
    let value = value.filter(|value| !value.is_null())?;
    let chat_id = int53_or_zero(value.get("chat_id"));
    let message_id = int53_or_zero(value.get("message_id"));
    (chat_id != 0 && message_id > 0).then_some((ChatId(chat_id), MessageId(message_id)))
}

pub(crate) fn parse_message_origin(value: Option<&Value>) -> Option<MessageOrigin> {
    let value = value?;
    match value.get("@type").and_then(Value::as_str) {
        Some("messageOriginUser") => Some(MessageOrigin::User {
            user_id: UserId(int53_or_zero(value.get("sender_user_id"))),
        }),
        Some("messageOriginHiddenUser") => Some(MessageOrigin::HiddenUser {
            sender_name: json_name_str(value, "sender_name"),
        }),
        Some("messageOriginChat") => Some(MessageOrigin::Chat {
            chat_id: ChatId(int53_or_zero(value.get("sender_chat_id"))),
            author_signature: json_name_str(value, "author_signature"),
        }),
        Some("messageOriginChannel") => Some(MessageOrigin::Channel {
            chat_id: ChatId(int53_or_zero(value.get("chat_id"))),
            message_id: MessageId(int53_or_zero(value.get("message_id"))),
            author_signature: json_name_str(value, "author_signature"),
        }),
        _ => None,
    }
}

pub(crate) fn parse_reply_to(value: Option<&Value>) -> Option<MessageReplyTo> {
    let value = value?;
    if value.is_null() {
        return None;
    }
    match value.get("@type").and_then(Value::as_str) {
        Some("messageReplyToMessage") => {
            let message_id = int53_or_zero(value.get("message_id"));
            if message_id == 0 {
                return None;
            }
            let (quote_text, quote_entities) = value
                .get("quote")
                .and_then(|quote| {
                    if quote.is_null() {
                        return None;
                    }
                    let (mut text, mut entities) = parse_caption(quote.get("text"));
                    // A quote from a rich message comes as `rich_texts` with
                    // an empty `text` (`schema/td_api.tl:3471`).
                    if text.is_empty()
                        && let Some(rich_texts) = quote.get("rich_texts").and_then(Value::as_array)
                    {
                        (text, entities) = crate::rich::quote_rich_texts_display(rich_texts);
                    }
                    if text.is_empty() {
                        None
                    } else {
                        Some((Some(text), entities))
                    }
                })
                .unwrap_or_default();
            let content_preview = value.get("content").and_then(|content| {
                if content.is_null() {
                    return None;
                }
                let preview = parse_content(Some(content)).0.preview();
                if preview.is_empty() {
                    None
                } else {
                    Some(preview)
                }
            });
            let reply_content = value
                .get("content")
                .filter(|content| !content.is_null())
                .map(|content| Box::new(parse_content(Some(content)).0));
            Some(MessageReplyTo::Message(ReplyToMessage {
                chat_id: ChatId(int53_or_zero(value.get("chat_id"))),
                message_id: MessageId(message_id),
                quote_text,
                quote_entities,
                content_preview,
                origin: parse_message_origin(value.get("origin")),
                origin_send_date: value
                    .get("origin_send_date")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .sat_i32(),
                content: reply_content,
            }))
        }
        Some("messageReplyToStory") => {
            let story_id = value
                .get("story_id")
                .and_then(Value::as_i64)
                .and_then(|id| i32::try_from(id).ok())
                .filter(|id| *id > 0)?;
            Some(MessageReplyTo::Story {
                poster_chat_id: ChatId(int53_or_zero(value.get("story_poster_chat_id"))),
                story_id,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::{MessageSchedulingState, parse_message_scheduling_state};
    use serde_json::json;

    #[test]
    fn a_scheduled_state_keeps_its_repeat_period() {
        let state = json!({
            "@type": "messageSchedulingStateSendAtDate",
            "send_date": 1_800_000_000,
            "repeat_period": 86_400,
        });
        assert_eq!(
            parse_message_scheduling_state(Some(&state)),
            Some(MessageSchedulingState::SendAtDate {
                send_date: 1_800_000_000,
                repeat_period: 86_400
            })
        );
        // Older answers have none: never repeated.
        let plain = json!({"@type": "messageSchedulingStateSendAtDate", "send_date": 5});
        assert_eq!(
            parse_message_scheduling_state(Some(&plain)),
            Some(MessageSchedulingState::SendAtDate {
                send_date: 5,
                repeat_period: 0
            })
        );
    }
}
