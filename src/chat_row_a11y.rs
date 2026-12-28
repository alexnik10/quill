//! Screen-reader accessible names for the chat-list sidebar: chat-list rows
//! (`session_chat_row`, `archive-row`, `archive-bar`, `community-row`,
//! following Unigram's flat 9-segment order while matching Quill's visual
//! badges, reactions, and secret chat previews), folder tabs / rail
//! (`format_folder_tab_label`), and the stories strip
//! (`format_story_compact_label`, `format_story_tile_label`).
#![deny(clippy::indexing_slicing)]

use crate::chatlist_style::ChatPreviewStyle;
use crate::display_text;
use crate::lang::{Key, keys, tr, tr_with, trn};
use crate::peer_badge::{TitleBadge, shows_call_badge};
use crate::promotion::RowBadge;
use crate::state::{
    ChatSummary, DraftPreview, RowForum, RowStatusIcon, RowTopicsView, SearchMediaRowKind,
};
use crate::telegram::envelope::ChatKind;

fn title_badge_label(badge: TitleBadge, is_user: bool) -> Option<&'static str> {
    match badge {
        TitleBadge::Scam => Some(tr(keys::Q_CHATLIST_A11Y_SCAM)),
        TitleBadge::Fake => Some(tr(keys::Q_CHATLIST_A11Y_FAKE)),
        TitleBadge::Verified => Some(tr(keys::Q_CHATLIST_A11Y_VERIFIED)),
        // Only users can be Premium; channels can carry an emoji status too.
        TitleBadge::EmojiStatus(_) | TitleBadge::PremiumStar => {
            is_user.then(|| tr(keys::Q_CHATLIST_A11Y_PREMIUM_ACCOUNT))
        }
    }
}

/// All resolved facts needed to format one chat row's flat `aria_label`.
///
/// Callers must pass pre-filtered flags matching the visual row:
/// `is_bot`, `online`, `title_badge`, and `muted` are already `false`/`None`
/// for Saved Messages (`self_chat`), and `online` is `false` for bots.
#[derive(Debug, Clone)]
pub struct ChatRowA11yInput<'a> {
    pub chat: &'a ChatSummary,
    /// Displayed title (`"Saved Messages"` when `self_chat` is true, else `chat.title`).
    pub title: &'a str,
    /// True for the account's own Saved Messages chat.
    pub self_chat: bool,
    /// True when rendered inside the Archive list (controls pinned check).
    pub archived: bool,
    /// True when the peer of a non-saved private chat is a bot (`user.is_bot`).
    pub is_bot: bool,
    /// True when the visual row shows an online dot (`!saved && session.chat_peer_online(chat)`).
    pub online: bool,
    /// Visual title badge from [`crate::peer_badge::title_badge`] (`None` for Saved Messages).
    pub title_badge: Option<TitleBadge>,
    /// Effective mute state (`!saved && session.effective_muted(chat)`).
    /// Callers must never pass raw `chat.is_muted()`.
    pub muted: bool,
    /// Visible sender prefix for the last message (e.g. `"You"`, `"Alice"`), when shown.
    pub preview_sender: Option<&'a str>,
    /// The caption shown in place of the last message's own text, as an album's
    /// may stand on another of its pictures.
    pub caption: Option<&'a (String, ChatPreviewStyle)>,
    /// Forum row state (`session.chat_row_forum(chat.id)`), if displayed as a forum.
    pub forum: Option<&'a RowForum>,
    /// Active promotion badge (`RowBadge { label, preview }`), if any.
    pub promotion: Option<&'a RowBadge>,
    /// Pre-formatted readable audio timestamp of `chat.last_message().date`
    /// (from [`crate::local_time::list_audio_stamp`]).
    pub date_audio: Option<&'a str>,
}

fn one_line_trimmed(text: &str) -> String {
    display_text::filtered(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn push_non_empty(parts: &mut Vec<String>, text: impl Into<String>) {
    let text = text.into();
    if !text.is_empty() {
        parts.push(text);
    }
}

fn media_label_and_fallback(icon: &str) -> Option<(Key, &'static str)> {
    match icon {
        "\u{1F5BC}" => Some((keys::IN_DLG_PHOTO, "Photo")),
        "\u{1F3AC}" => Some((keys::IN_DLG_VIDEO, "Video")),
        "\u{1F3A5}" => Some((keys::IN_DLG_VIDEO_MESSAGE, "Video note")),
        "\u{1F39E}" => Some((keys::Q_MEDIA_GIF, "GIF")),
        "\u{1F399}" => Some((keys::IN_DLG_AUDIO, "Voice message")),
        "\u{1F3B5}" => Some((keys::IN_DLG_AUDIO_FILE, "Audio")),
        "\u{1F4CE}" => Some((keys::IN_DLG_FILE, "Document")),
        "\u{1F4CA}" => Some((keys::IN_DLG_POLL, "Poll")),
        _ => None,
    }
}

/// Whether the preview is the word for a picture or file without a text
/// ("Photo"), not something a person wrote.
pub fn preview_is_label(chat: &ChatSummary) -> bool {
    chat.last_preview_style()
        .icon
        .and_then(media_label_and_fallback)
        .is_some_and(|(_, label)| chat.last_preview() == label)
}

fn format_last_message_summary(
    chat: &ChatSummary,
    caption: Option<&(String, ChatPreviewStyle)>,
) -> String {
    let (text, style) = match caption {
        Some((text, style)) => (text.as_str(), style),
        None => (chat.last_preview(), chat.last_preview_style()),
    };
    let text = one_line_trimmed(text);
    let Some((media_key, fallback)) = style.icon.and_then(media_label_and_fallback) else {
        return text;
    };
    let media_label = tr(media_key);
    if text.is_empty()
        || text.eq_ignore_ascii_case(fallback)
        || text.eq_ignore_ascii_case(media_label)
    {
        media_label.to_string()
    } else {
        format!("{media_label}, {text}")
    }
}

/// Normalize a `RowTopic.name` for speech and menu labels: strip the synthetic
/// `"# "` prefix added for the General topic, filter display control characters,
/// and collapse whitespace onto a single line.
pub fn clean_forum_topic_name(raw: &str) -> Option<String> {
    let stripped = raw.strip_prefix("# ").unwrap_or(raw);
    let cleaned = one_line_trimmed(stripped);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Active topic name for the forum row (`jump` target when set, else the
/// first listed topic, which is ordered by `last_message_id` — even though
/// the visual message line does not repeat the topic name when `jump` is `None`).
fn active_forum_topic_name(forum: &RowForum) -> Option<String> {
    let topic = forum
        .jump
        .and_then(|id| forum.topics.iter().find(|topic| topic.id == id))
        .or_else(|| forum.topics.first())?;
    clean_forum_topic_name(&topic.name)
}

/// Format a chat-list row's cohesive flat `aria_label` in Unigram's 9-segment order:
///
/// 1. Secret chat (`"Secret chat. "` period separator) / promotion label
/// 2. Type + title + visual title badge + online / active video chat
/// 3. Pinned
/// 4. Unread (forum unread topics only for forums; `unread_indicator` otherwise)
/// 5. Unread mentions
/// 6. Unread reactions (singular `"New reaction"`, matching visual heart icon)
/// 7. Muted (`effective_muted`, pre-filtered by caller for Saved Messages)
/// 8. Preview (promo announcement / unsupported gate / activity / draft /
///    optional forum empty-topics status + optional topic + sender +
///    media-enriched summary, including secret chats / empty-chat fallback)
/// 9. Delivery status & readable audio date/time (omitted when draft, activity,
///    promotion, unsupported gate, or empty chat is shown)
pub fn format_chat_row_label(input: &ChatRowA11yInput<'_>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let is_secret = matches!(input.chat.kind, ChatKind::Secret { .. });

    // Segment 1: promotion label (secret chat prefix joins with ". " at the end).
    if let Some(promo) = input.promotion {
        push_non_empty(&mut parts, one_line_trimmed(&promo.label));
    }

    // Segment 2: type + title + visual badge + presence / active video chat.
    match input.chat.kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } | ChatKind::Unknown => {
            let is_user = !matches!(input.chat.kind, ChatKind::Unknown);
            if input.is_bot {
                parts.push(tr(keys::STATUS_BOT).to_string());
            }
            let title = if input.self_chat {
                tr(keys::SAVED_MESSAGES).to_string()
            } else {
                one_line_trimmed(input.title)
            };
            push_non_empty(&mut parts, title);
            if let Some(label) = input
                .title_badge
                .and_then(|badge| title_badge_label(badge, is_user))
            {
                parts.push(label.to_string());
            }
            if input.online {
                parts.push(tr(keys::Q_PREFS_ONLINE).to_string());
            }
        }
        ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. } => {
            let kind_label = if input.chat.kind.is_channel() {
                tr(keys::Q_MISC_CHANNEL)
            } else if input.chat.is_forum_chat() {
                tr(keys::Q_CHATLIST_A11Y_FORUM)
            } else {
                tr(keys::Q_MISC_GROUP)
            };
            parts.push(kind_label.to_string());
            push_non_empty(&mut parts, one_line_trimmed(input.title));
            if let Some(label) = input
                .title_badge
                .and_then(|badge| title_badge_label(badge, false))
            {
                parts.push(label.to_string());
            }
            if shows_call_badge(input.chat.video_chat.as_ref()) {
                parts.push(tr(keys::Q_CHATLIST_A11Y_VIDEO_CHAT_ACTIVE).to_string());
            }
        }
    }

    // Segment 3: pinned in the current list.
    if input.chat.is_pinned_in(input.archived) {
        parts.push(tr(keys::SR_CHAT_PINNED).to_string());
    }

    // Segment 4: unread (matches visual badge rules; forums only count topics).
    let mut unread_emitted = false;
    match input.forum {
        Some(forum) => {
            if forum.unread_topics > 0 {
                parts.push(trn(
                    keys::Q_CHATLIST_A11Y_UNREAD_TOPICS,
                    forum.unread_topics,
                ));
                unread_emitted = true;
            }
        }
        None => match input.chat.unread_indicator() {
            Some((0, true)) => {
                parts.push(tr(keys::Q_CHATLIST_MARKED_AS_UNREAD_2).to_string());
                unread_emitted = true;
            }
            Some((count, false)) => {
                parts.push(trn(keys::Q_CHATLIST_A11Y_NEW_MESSAGES, count));
                unread_emitted = true;
            }
            Some((_, true)) | None => {}
        },
    }

    // Segment 5: unread mentions.
    if input.chat.unread_mention_count > 0 {
        parts.push(trn(
            keys::Q_PEOPLE_TOPIC_INFO_MENTIONS_COUNT,
            input.chat.unread_mention_count,
        ));
    }

    // Segment 6: unread reactions (singular, no count — matches visual `reaction_badge`).
    if input.chat.unread_reaction_count > 0 {
        parts.push(tr(keys::Q_CHATLIST_A11Y_NEW_REACTION).to_string());
    }

    // Segment 7: effective mute state (pre-filtered by caller for Saved Messages).
    if input.muted {
        parts.push(tr(keys::NOTIFICATION_EXCEPTIONS_MUTED).to_string());
    }

    // Segment 8: preview (mutually exclusive) + status/date suppression.
    let mut suppress_status_date = input.promotion.is_some();
    let promo_preview = input
        .promotion
        .and_then(|promo| promo.preview.as_deref())
        .map(one_line_trimmed)
        .filter(|text| !text.is_empty());

    if let Some(text) = promo_preview {
        parts.push(text);
        suppress_status_date = true;
    } else if let Some(reason) = input.chat.kind.gate_reason() {
        push_non_empty(&mut parts, one_line_trimmed(reason));
        suppress_status_date = true;
    } else if let Some(activity) = input
        .chat
        .peer_activity_label()
        .map(|text| one_line_trimmed(&text))
        .filter(|text| !text.is_empty())
    {
        parts.push(activity);
        suppress_status_date = true;
    } else if let Some(draft) = input.chat.draft_preview() {
        parts.push(format_draft_a11y(&draft));
        suppress_status_date = true;
    } else {
        let mut forum_status_pushed = false;
        if let Some(forum) = input.forum
            && forum.topics.is_empty()
        {
            let status = match &forum.topics {
                RowTopicsView::Loading => tr(keys::CONTACTS_LOADING),
                RowTopicsView::Failed => tr(keys::Q_CHATLIST_A11Y_TOPICS_COULD_NOT_LOAD),
                RowTopicsView::Listed(_) => tr(keys::FILTERS_NO_CHATS),
            };
            push_non_empty(&mut parts, status);
            forum_status_pushed = true;
        }
        if let Some(last) = input.chat.last_message() {
            // Secret chats include their last-message preview here, matching
            // Quill's visual chat row (`ChatSummary::sidebar_line`).
            if let Some(forum) = input.forum
                && let Some(topic) = active_forum_topic_name(forum)
            {
                parts.push(tr_with(keys::Q_CHATLIST_A11Y_TOPIC, &[("topic", &topic)]));
            }
            let preview_sender = input
                .preview_sender
                .map(one_line_trimmed)
                .filter(|name| !name.is_empty());
            let sender = if last.is_outgoing && preview_sender.is_some() {
                Some(tr(keys::FROM_YOU).to_string())
            } else {
                preview_sender
            };
            let summary = format_last_message_summary(input.chat, input.caption);
            let preview_line = match (sender, summary.is_empty()) {
                (Some(sender), false) => format!("{sender}: {summary}"),
                (Some(sender), true) => sender,
                (None, false) => summary,
                (None, true) => String::new(),
            };
            push_non_empty(&mut parts, preview_line);
        } else {
            suppress_status_date = true;
            // Match `ChatSummary::sidebar_line`: empty secret chats already lead
            // with "Secret chat.", and chats that already announced unread count
            // or a forum topics status omit "No messages yet".
            if !is_secret && !unread_emitted && !forum_status_pushed {
                parts.push(tr(keys::Q_CHATLIST_A11Y_NO_MESSAGES_YET).to_string());
            }
        }
    }

    // Segment 9: delivery status & readable audio date/time.
    if !suppress_status_date && let Some(last) = input.chat.last_message() {
        let date = input
            .date_audio
            .map(one_line_trimmed)
            .filter(|text| !text.is_empty());
        let status_date = if last.is_outgoing {
            match input.chat.row_status() {
                RowStatusIcon::Sending => tr(keys::SR_CHAT_SENDING).to_string(),
                RowStatusIcon::Failed => match date {
                    Some(date) => format!("{}, {date}", tr(keys::Q_CHATLIST_FAILED_TO_SEND)),
                    None => tr(keys::Q_CHATLIST_FAILED_TO_SEND).to_string(),
                },
                RowStatusIcon::Read => match date {
                    Some(date) => tr_with(keys::Q_CHATLIST_A11Y_READ_AT, &[("date", &date)]),
                    None => tr(keys::SR_MESSAGE_SEEN).to_string(),
                },
                RowStatusIcon::Sent | RowStatusIcon::None => match date {
                    Some(date) => tr_with(keys::Q_CHATLIST_A11Y_SENT_AT, &[("date", &date)]),
                    None => tr(keys::SR_CHAT_SENT).to_string(),
                },
            }
        } else {
            match date {
                Some(date) => tr_with(keys::Q_CHATLIST_A11Y_RECEIVED_AT, &[("date", &date)]),
                None => tr(keys::SR_CHAT_RECEIVED).to_string(),
            }
        };
        push_non_empty(&mut parts, status_date);
    }

    let body = parts.join(", ");
    if is_secret {
        let secret = tr(keys::Q_PEOPLE_SECRET_CHAT);
        if body.is_empty() {
            secret.to_string()
        } else {
            format!("{secret}. {body}")
        }
    } else {
        body
    }
}

/// Format the screen-reader label for the expanded `archive-row` (`summary: Some(...)`)
/// and the collapsed `archive-bar` (`summary: None`).
pub fn format_archive_row_label(unread_chats: usize, summary: Option<&str>) -> String {
    let mut parts = vec![tr(keys::ARCHIVED_NAME).to_string()];
    if unread_chats > 0 {
        parts.push(trn(keys::Q_CHATLIST_A11Y_UNREAD_CHATS, unread_chats));
    }
    if let Some(summary) = summary.map(one_line_trimmed).filter(|s| !s.is_empty()) {
        parts.push(summary);
    }
    parts.join(", ")
}

/// Format the screen-reader label for a collapsed `community-row`.
pub fn format_community_row_label(
    title: &str,
    unread: usize,
    has_mentions: bool,
    joined_names: &str,
    date_audio: Option<&str>,
) -> String {
    let mut parts = vec![tr(keys::COMMUNITY_TITLE).to_string()];
    push_non_empty(&mut parts, one_line_trimmed(title));
    if unread > 0 {
        parts.push(trn(keys::Q_CHATLIST_A11Y_UNREAD_CHATS, unread));
    }
    if has_mentions {
        parts.push(tr(keys::Q_CHATLIST_A11Y_HAS_MENTIONS).to_string());
    }
    push_non_empty(&mut parts, one_line_trimmed(joined_names));
    if let Some(date) = date_audio.map(one_line_trimmed).filter(|s| !s.is_empty()) {
        parts.push(date);
    }
    parts.join(", ")
}

/// Format the screen-reader label for a folder tab (horizontal strip or
/// vertical left rail): `"{name}"`, plus `", {N} unread chats"` when a badge
/// is shown, plus `", Muted"` when every counted unread chat in the folder is
/// muted.
pub fn format_folder_tab_label(name: &str, badge: Option<crate::state::FolderBadge>) -> String {
    let mut parts = Vec::new();
    push_non_empty(&mut parts, one_line_trimmed(name));
    if let Some(badge) = badge
        && let Ok(count) = usize::try_from(badge.count)
        && count > 0
    {
        parts.push(trn(keys::Q_CHATLIST_A11Y_UNREAD_CHATS, count));
        if badge.muted {
            parts.push(tr(keys::NOTIFICATION_EXCEPTIONS_MUTED).to_string());
        }
    }
    parts.join(", ")
}

/// Format the screen-reader label for the collapsed `story-compact` stack
/// button beside the search field.
///
/// Falls back to `Q_MEDIA_SHOW_STORIES` when `total == 0` (preserving the
/// existing localized fallback key for empty/placeholder-only strips).
pub fn format_story_compact_label(total: usize, unseen: usize) -> String {
    if total == 0 {
        return tr(keys::Q_MEDIA_SHOW_STORIES).to_string();
    }
    let total_text = total.to_string();
    if unseen > 0 {
        let unseen_text = trn(keys::Q_CHATLIST_A11Y_STORIES_UNSEEN, unseen);
        tr_with(
            keys::Q_CHATLIST_A11Y_STORIES_COMPACT_UNSEEN,
            &[("count", &total_text), ("unseen", &unseen_text)],
        )
    } else {
        tr_with(
            keys::Q_CHATLIST_A11Y_STORIES_COMPACT,
            &[("count", &total_text)],
        )
    }
}

/// Upload status surfaced on a story tile's accessible label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoryTileUploadView {
    None,
    Uploading,
    Failed,
}

/// Pure inputs for [`format_story_tile_label`].
#[derive(Debug, Clone, Copy)]
pub struct StoryTileA11yInput<'a> {
    pub title: &'a str,
    pub own: bool,
    pub has_active_story: bool,
    pub unread_count: usize,
    pub has_close_friends: bool,
    pub has_live: bool,
    pub upload: StoryTileUploadView,
}

/// Format the screen-reader label for one `#story-tray` tile.
pub fn format_story_tile_label(input: &StoryTileA11yInput<'_>) -> String {
    let base = if input.own {
        if input.has_active_story || input.upload != StoryTileUploadView::None {
            tr(keys::STORY_MY_STORY).to_string()
        } else {
            tr(keys::STORY_ADD_BUTTON).to_string()
        }
    } else {
        let name = one_line_trimmed(input.title);
        if name.is_empty() {
            tr(keys::Q_MEDIA_STORIES).to_string()
        } else {
            name
        }
    };
    let mut parts = vec![base];
    match input.upload {
        StoryTileUploadView::Uploading => {
            parts.push(tr(keys::Q_CHATLIST_A11Y_STORY_UPLOADING).to_string());
        }
        StoryTileUploadView::Failed => {
            parts.push(tr(keys::SR_CHAT_FAILED).to_string());
        }
        StoryTileUploadView::None => {
            if input.unread_count == 1 {
                parts.push(tr(keys::Q_CHATLIST_A11Y_STORY_UNSEEN).to_string());
            } else if input.unread_count > 1 {
                parts.push(trn(
                    keys::Q_CHATLIST_A11Y_STORIES_UNSEEN,
                    input.unread_count,
                ));
            }
        }
    }
    if input.has_close_friends {
        parts.push(tr(keys::Q_MEDIA_STORY_PRIVACY_CLOSE_FRIENDS).to_string());
    }
    if input.has_live {
        parts.push(tr(keys::Q_MEDIA_STORY_VIEWER_LIVE).to_string());
    }
    parts.join(", ")
}

/// Pure inputs for [`format_search_top_label`].
#[derive(Debug, Clone, Copy)]
pub struct SearchTopA11yInput<'a> {
    /// Full chat title (or short tile fallback if title is empty).
    pub title: &'a str,
    /// True for the account's own Saved Messages chat.
    pub self_chat: bool,
    pub online: bool,
    pub unread_count: i32,
    pub marked_unread: bool,
    pub muted: bool,
}

/// Format the screen-reader label for one `#search-frequent-strip` tile
/// (`SearchRow::Top`): `"{title}[, Online][, {N} new message(s)|, Marked as unread][, Muted]"`.
pub fn format_search_top_label(input: &SearchTopA11yInput<'_>) -> String {
    let mut parts = Vec::new();
    let base = if input.self_chat {
        tr(keys::SAVED_MESSAGES).to_string()
    } else {
        one_line_trimmed(input.title)
    };
    push_non_empty(&mut parts, base);
    if !input.self_chat && input.online {
        parts.push(tr(keys::Q_PREFS_ONLINE).to_string());
    }
    if input.unread_count > 0 {
        parts.push(trn(keys::Q_CHATLIST_A11Y_NEW_MESSAGES, input.unread_count));
    } else if input.marked_unread {
        parts.push(tr(keys::Q_CHATLIST_MARKED_AS_UNREAD_2).to_string());
    }
    if !input.self_chat && input.muted {
        parts.push(tr(keys::NOTIFICATION_EXCEPTIONS_MUTED).to_string());
    }
    parts.join(", ")
}

fn format_draft_a11y(draft: &DraftPreview) -> String {
    let text = one_line_trimmed(&draft.text);
    match (draft.reply, text.is_empty()) {
        (true, true) => tr(keys::Q_CHATLIST_A11Y_DRAFT_REPLY).to_string(),
        (true, false) => tr_with(keys::Q_CHATLIST_A11Y_DRAFT_REPLY_TEXT, &[("text", &text)]),
        (false, true) => tr(keys::Q_CHATLIST_A11Y_DRAFT).to_string(),
        (false, false) => tr_with(keys::Q_CHATLIST_A11Y_DRAFT_TEXT, &[("text", &text)]),
    }
}

/// Whether [`format_search_chat_label`] should announce the `"Channel"` kind
/// prefix (omitted on the `Channels` search tab where every row is a channel).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchChatKindPrefix {
    #[default]
    Include,
    OmitChannel,
}

/// Pure inputs for [`format_search_chat_label`].
#[derive(Debug, Clone, Copy)]
pub struct SearchChatA11yInput<'a> {
    /// `None` for chats not yet created locally (e.g. uncreated Saved Messages).
    pub kind: Option<&'a ChatKind>,
    pub kind_prefix: SearchChatKindPrefix,
    pub is_forum: bool,
    pub title: &'a str,
    /// True for the account's own Saved Messages chat.
    pub self_chat: bool,
    pub is_bot: bool,
    /// Visual title badge from [`crate::peer_badge::title_badge`] (`None` for Saved Messages).
    pub title_badge: Option<TitleBadge>,
    /// Active draft preview from [`crate::state::ChatSummary::sidebar_line`] when
    /// the row's preview line is a draft, formatted identically to the regular chat list.
    pub draft: Option<&'a DraftPreview>,
    pub preview: &'a str,
}

/// Format the flat screen-reader label for a search chat/channel row
/// (`Recents`, `Chats`, `Public chats`, `Channels you joined`, `Similar channels`)
/// without repeating the section name. Secret chats include their preview line
/// (matching Quill's visual row and [`format_chat_row_label`]), omitting only the
/// redundant `"Secret chat"` fallback for empty secret chats.
pub fn format_search_chat_label(input: &SearchChatA11yInput<'_>) -> String {
    let is_secret = matches!(input.kind, Some(ChatKind::Secret { .. }));
    let is_user = matches!(
        input.kind,
        Some(ChatKind::Private { .. } | ChatKind::Secret { .. })
    );
    let mut parts = Vec::new();
    match input.kind {
        Some(ChatKind::Private { .. }) if input.is_bot && !input.self_chat => {
            parts.push(tr(keys::STATUS_BOT).to_string());
        }
        Some(kind @ (ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. })) => {
            let kind_label = if kind.is_channel() {
                (input.kind_prefix == SearchChatKindPrefix::Include)
                    .then(|| tr(keys::Q_MISC_CHANNEL))
            } else if input.is_forum {
                Some(tr(keys::Q_CHATLIST_A11Y_FORUM))
            } else {
                Some(tr(keys::Q_MISC_GROUP))
            };
            if let Some(kind_label) = kind_label {
                parts.push(kind_label.to_string());
            }
        }
        _ => {}
    }
    let title = if input.self_chat {
        tr(keys::SAVED_MESSAGES).to_string()
    } else {
        one_line_trimmed(input.title)
    };
    push_non_empty(&mut parts, title);
    if !input.self_chat
        && let Some(label) = input
            .title_badge
            .and_then(|badge| title_badge_label(badge, is_user))
    {
        parts.push(label.to_string());
    }
    if let Some(draft) = input.draft {
        push_non_empty(&mut parts, format_draft_a11y(draft));
    } else {
        let preview = one_line_trimmed(input.preview);
        let redundant_secret_fallback = is_secret
            && (preview.eq_ignore_ascii_case("Secret chat")
                || preview.eq_ignore_ascii_case(tr(keys::Q_PEOPLE_SECRET_CHAT)));
        if !redundant_secret_fallback {
            push_non_empty(&mut parts, preview);
        }
    }
    let body = parts.join(", ");
    if is_secret {
        let secret = tr(keys::Q_PEOPLE_SECRET_CHAT);
        if body.is_empty() {
            secret.to_string()
        } else {
            format!("{secret}. {body}")
        }
    } else {
        body
    }
}

/// Format the flat screen-reader label for a found message row
/// (`SearchRow::Message`): `"{chat}, {preview}[, {date_audio}]"`.
pub fn format_search_message_label(
    chat_title: &str,
    saved: bool,
    preview: &str,
    date_audio: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    let chat_name = if saved {
        tr(keys::SAVED_MESSAGES).to_string()
    } else {
        one_line_trimmed(chat_title)
    };
    push_non_empty(&mut parts, chat_name);
    push_non_empty(&mut parts, one_line_trimmed(preview));
    if let Some(date) = date_audio.map(one_line_trimmed).filter(|s| !s.is_empty()) {
        parts.push(date);
    }
    parts.join(", ")
}

fn search_media_kind_label(kind: SearchMediaRowKind) -> Option<&'static str> {
    match kind {
        SearchMediaRowKind::Photo => Some(tr(keys::IN_DLG_PHOTO)),
        SearchMediaRowKind::Video => Some(tr(keys::IN_DLG_VIDEO)),
        SearchMediaRowKind::VideoNote => Some(tr(keys::IN_DLG_VIDEO_MESSAGE)),
        SearchMediaRowKind::File => Some(tr(keys::IN_DLG_FILE)),
        SearchMediaRowKind::Audio => Some(tr(keys::IN_DLG_AUDIO_FILE)),
        SearchMediaRowKind::Voice => Some(tr(keys::IN_DLG_AUDIO)),
        SearchMediaRowKind::Gif => Some(tr(keys::Q_MEDIA_GIF)),
        SearchMediaRowKind::Poll => Some(tr(keys::IN_DLG_POLL)),
        SearchMediaRowKind::Link | SearchMediaRowKind::Other => None,
    }
}

/// Format the flat screen-reader label for a shared-media search row
/// (`search_media_row`): `"[<kind>, ]{label}, {chat_title}[, {date_audio}]"`.
/// Always prepends the localized media type (deduplicated against `label`)
/// for media items, while omitting the type prefix for links.
pub fn format_search_media_label(
    kind: SearchMediaRowKind,
    label: &str,
    chat_title: &str,
    saved: bool,
    date_audio: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    let trimmed_label = one_line_trimmed(label);
    if let Some(kind_label) = search_media_kind_label(kind) {
        parts.push(kind_label.to_string());
        if !trimmed_label.is_empty() && !trimmed_label.eq_ignore_ascii_case(kind_label) {
            parts.push(trimmed_label);
        }
    } else {
        push_non_empty(&mut parts, trimmed_label);
    }
    let chat_name = if saved {
        tr(keys::SAVED_MESSAGES).to_string()
    } else {
        one_line_trimmed(chat_title)
    };
    push_non_empty(&mut parts, chat_name);
    if let Some(date) = date_audio.map(one_line_trimmed).filter(|s| !s.is_empty()) {
        parts.push(date);
    }
    parts.join(", ")
}

/// Format the flat screen-reader label for a mini-app row on the `Apps` search
/// tab (`SearchRow::App`): `"{title}[, {subtitle}]"`.
pub fn format_search_app_label(title: &str, subtitle: &str) -> String {
    let mut parts = Vec::new();
    push_non_empty(&mut parts, one_line_trimmed(title));
    push_non_empty(&mut parts, one_line_trimmed(subtitle));
    parts.join(", ")
}

/// Format the flat screen-reader label for a found public story row
/// (`SearchRow::Story`): `"{chat_title}[, {date_audio}]"`.
pub fn format_search_story_label(chat_title: &str, date_audio: Option<&str>) -> String {
    let mut parts = Vec::new();
    push_non_empty(&mut parts, one_line_trimmed(chat_title));
    if let Some(date) = date_audio.map(one_line_trimmed).filter(|s| !s.is_empty()) {
        parts.push(date);
    }
    parts.join(", ")
}

#[cfg(test)]
#[path = "chat_row_a11y_tests.rs"]
mod tests;
