//! Subsection tabs: bots with topics, forums with tabs, live topic updates.
//!
//! Telegram Desktop shows topic tabs (`HistoryView::SubsectionTabs`) for a
//! bot whose `userTypeBot.has_topics` is set and for a forum supergroup with
//! `supergroup.has_forum_tabs` (`PeerData::displaySubsectionTabs`,
//! `data_peer.cpp`).
use super::*;
use crate::subsection_tabs::SubsectionTabsMode;
use crate::telegram::envelope::{
    ForumTopicInfoUpdate, ForumTopicUpdate, ParsedMessage, TopicLastMessage,
};

/// `QUILL_TRACE_TOPICS=1`: print every write of a topic's unread count with
/// its source, to compare Quill's badges with TDLib's answers. Temporary.
pub(crate) fn trace_topic_unread(source: &str, chat_id: i64, topic: &ForumTopic) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("QUILL_TRACE_TOPICS").is_some()) {
        eprintln!(
            "quill topics: {source} chat={chat_id} topic={} unread={} read_inbox={} last={}",
            topic.forum_topic_id,
            topic.unread_count,
            topic.last_read_inbox_message_id,
            topic.last_message_id
        );
    }
}

/// A topic read up to (or past) its last message has nothing unread,
/// whatever count came with it.
pub(crate) fn settle_topic_unread(topic: &mut ForumTopic) {
    if topic.last_message_id != 0 && topic.last_read_inbox_message_id >= topic.last_message_id {
        topic.unread_count = 0;
    }
}

/// What a topic tab shows for unread messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicBadge {
    None,
    /// The server's unread count (the topic has a known read position).
    Count(i32),
    /// Unread without a trustworthy count: a dot.
    Dot,
}

/// How many topic titles a chat row lists (`kShowTopicNamesCount`).
pub const ROW_TOPIC_COUNT: usize = 8;

/// One topic title on a chat row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowTopic {
    pub id: i32,
    pub name: String,
    pub unread: bool,
    /// The topic's custom emoji icon (0 = none), drawn before the title.
    pub icon: i64,
}

/// The topic titles of a forum row: not here yet (the row reads "Loading…"),
/// failed with no list held (the row offers a retry), or what the list
/// answered (empty reads "No chats").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowTopicsView {
    Loading,
    Failed,
    Listed(Vec<RowTopic>),
}

impl RowTopicsView {
    /// The topic list neither arrived nor failed.
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

impl std::ops::Deref for RowTopicsView {
    type Target = [RowTopic];

    fn deref(&self) -> &[RowTopic] {
        match self {
            Self::Loading | Self::Failed => &[],
            Self::Listed(topics) => topics,
        }
    }
}

/// What a forum's chat row shows below the name: the topic titles and the
/// unread-topic count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowForum {
    pub topics: RowTopicsView,
    /// The badge counts topics, not messages: the unmuted topics with unread
    /// messages, or all of them when every one is muted
    /// (`IncludeInBadge::UnmutedOrAll`).
    pub unread_topics: i32,
    /// Every unread topic is muted: the badge is grey.
    pub badge_muted: bool,
    /// The topic of the forum's last message when it has unread messages:
    /// the jump chip opens it.
    pub jump: Option<i32>,
}

/// The bot-side topic flags of a private chat (`userTypeBot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotTopics {
    /// `userTypeBot.allows_users_to_create_topics`.
    pub allows_users_to_create_topics: bool,
}

impl Session {
    /// Record `supergroup.has_forum_tabs` (`updateSupergroup` / `getSupergroup`).
    pub fn set_supergroup_forum_tabs(&mut self, supergroup_id: i64, has_forum_tabs: bool) {
        if has_forum_tabs {
            self.threads.forum_tabs_supergroups.insert(supergroup_id);
        } else {
            self.threads.forum_tabs_supergroups.remove(&supergroup_id);
        }
    }

    /// Record `supergroup.has_forum_sidebar` (`updateSupergroup` / `getSupergroup`).
    pub fn set_supergroup_forum_sidebar(&mut self, supergroup_id: i64, has_forum_sidebar: bool) {
        if has_forum_sidebar {
            self.threads.forum_sidebar_supergroups.insert(supergroup_id);
        } else {
            self.threads
                .forum_sidebar_supergroups
                .remove(&supergroup_id);
        }
    }

    /// `supergroup.has_forum_sidebar`, kept so a topics toggle sends it back.
    pub fn supergroup_has_forum_sidebar(&self, supergroup_id: i64) -> bool {
        self.threads
            .forum_sidebar_supergroups
            .contains(&supergroup_id)
    }

    /// `Some` for a private chat with a bot that has topics
    /// (`userTypeBot.has_topics`; Telegram Desktop `UserData::isForum`).
    pub fn bot_topics(&self, chat_id: ChatId) -> Option<BotTopics> {
        let chat = self.chats.get(&chat_id.0)?;
        let ChatKind::Private { user_id } = chat.kind else {
            return None;
        };
        let user = self.users.get(&user_id.0)?;
        (user.is_bot && user.has_topics).then_some(BotTopics {
            allows_users_to_create_topics: user.allows_users_to_create_topics,
        })
    }

    /// The chat is split into forum topics: a forum supergroup or a bot with
    /// topics (`PeerData::isForum`). Gates `getForumTopics`, topic selection
    /// and topic history.
    pub fn chat_has_topics(&self, chat_id: ChatId) -> bool {
        self.chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.is_forum_chat())
            || self.bot_topics(chat_id).is_some()
    }

    /// `SubsectionTabs::UsedFor` / `PeerData::displaySubsectionTabs`:
    /// - a bot with topics — but when the bot creates the topics itself
    ///   (`!allows_users_to_create_topics`, `Data::IsBotCreatesTopics`), only
    ///   once at least one topic exists (`displayAsForum`);
    /// - a forum supergroup with `has_forum_tabs` (`useSubsectionTabs`).
    pub fn subsection_tabs_used_for(&self, chat_id: ChatId) -> bool {
        if let Some(bot) = self.bot_topics(chat_id) {
            return bot.allows_users_to_create_topics
                || self
                    .threads
                    .forum_topics
                    .get(&chat_id.0)
                    .is_some_and(|topics| !topics.is_empty());
        }
        let Some(chat) = self.chats.get(&chat_id.0) else {
            return false;
        };
        match chat.kind {
            ChatKind::Supergroup {
                supergroup_id,
                is_channel: false,
            } => {
                chat.is_forum_chat() && self.threads.forum_tabs_supergroups.contains(&supergroup_id)
            }
            _ => false,
        }
    }

    /// Telegram Desktop's topic badge rule (`Data::ForumTopic::
    /// chatListBadgesState` + `RepliesList::displayedUnreadCount`): the
    /// server's `unread_count` is shown only when the topic has a read
    /// position (`read_inbox_max_id > 1`; `0` means the topic was never
    /// read, and the server's count is not meaningful then — TDLib passes
    /// both through unchanged, `ForumTopic.cpp`). Without one, a bot chat
    /// or a joined group shows a count-less unread mark when the topic's
    /// last message is newer than the whole chat's read position, else
    /// nothing.
    pub fn topic_badge(&self, chat_id: ChatId, topic: &ForumTopic) -> TopicBadge {
        if let Some(count) = topic_unread_count(topic) {
            return if count > 0 {
                TopicBadge::Count(count)
            } else {
                TopicBadge::None
            };
        }
        let Some(chat) = self.chats.get(&chat_id.0) else {
            return TopicBadge::None;
        };
        let member = self.bot_topics(chat_id).is_some()
            || matches!(
                chat.member_status(),
                Some(
                    crate::telegram::envelope::ChannelMemberStatus::Creator
                        | crate::telegram::envelope::ChannelMemberStatus::Administrator
                        | crate::telegram::envelope::ChannelMemberStatus::Member
                )
            );
        if member && topic.last_message_id > chat.last_read_inbox_message_id.0 {
            TopicBadge::Dot
        } else {
            TopicBadge::None
        }
    }

    /// Whether `topic` of the forum `chat_id` is muted: its own setting, or
    /// the forum's effective mute when it uses the default (tdesktop `Thread::muted`).
    pub fn topic_is_muted(&self, chat_id: ChatId, topic: &ForumTopic) -> bool {
        self.effective_forum_topic_muted(chat_id, topic)
    }

    /// Unread messages across the chat's topics as the badge counts them
    /// (tdesktop `History::chatListUnreadState` for a forum sums the topics'
    /// `displayedUnreadCount`): only topics with a trustworthy count, see
    /// [`Session::topic_badge`]. Zero for a chat without loaded topics.
    pub fn forum_topics_unread(&self, chat_id: ChatId) -> i32 {
        if !self.chat_has_topics(chat_id) {
            return 0;
        }
        self.threads.forum_topics.unread(chat_id.0)
    }

    /// Whether the chat list draws the chat as a forum row
    /// (`PeerData::displayAsForum`): a forum, or a bot with topics once the
    /// topics are the bot's own or at least one exists.
    pub fn chat_shown_as_forum(&self, chat_id: ChatId) -> bool {
        if self
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.is_forum_chat())
        {
            return true;
        }
        self.bot_topics(chat_id).is_some_and(|bot| {
            bot.allows_users_to_create_topics
                || self
                    .threads
                    .forum_topics
                    .get(&chat_id.0)
                    .is_some_and(|topics| !topics.is_empty())
        })
    }

    /// The preview lines the chat row is drawn with: a forum row is always
    /// the three-line one (name, topics, last message).
    pub fn chat_row_lines(&self, chat_id: ChatId, setting: u8) -> u8 {
        if self.chat_shown_as_forum(chat_id) {
            crate::chatlist_style::PREVIEW_LINES_MAX
        } else {
            setting
        }
    }

    /// The forum row's second line, `None` for any other chat.
    pub fn chat_row_forum(&self, chat_id: ChatId) -> Option<RowForum> {
        if !self.chat_shown_as_forum(chat_id) {
            return None;
        }
        let topics = self.chat_row_topics(chat_id);
        let (mut unmuted, mut muted) = (0usize, 0usize);
        for t in self
            .threads
            .forum_topics
            .get(&chat_id.0)
            .into_iter()
            .flatten()
        {
            if t.is_hidden || matches!(self.topic_badge(chat_id, t), TopicBadge::None) {
                continue;
            }
            if self.topic_is_muted(chat_id, t) {
                muted += 1;
            } else {
                unmuted += 1;
            }
        }
        let (shown, badge_muted) = if unmuted > 0 {
            (unmuted, false)
        } else {
            (muted, muted > 0)
        };
        let jump = topics.first().filter(|t| t.unread).map(|t| t.id);
        Some(RowForum {
            unread_topics: i32::try_from(shown).unwrap_or(i32::MAX),
            badge_muted,
            jump,
            topics: if self.threads.forum_topics.contains_key(&chat_id.0) {
                RowTopicsView::Listed(topics)
            } else if self.threads.forum_topics_failed(chat_id.0) {
                RowTopicsView::Failed
            } else {
                RowTopicsView::Loading
            },
        })
    }

    /// The chat-list row's topic titles for a chat with topics: the most
    /// recently active topics first (Telegram Desktop's `Forum::
    /// reorderLastTopics`, at most `kShowTopicNamesCount` = 8), each with
    /// whether it has unread messages. Empty until topics are loaded.
    pub fn chat_row_topics(&self, chat_id: ChatId) -> Vec<RowTopic> {
        if !self.chat_has_topics(chat_id) {
            return Vec::new();
        }
        let mut topics: Vec<&ForumTopic> = self
            .ordered_forum_topic_refs(chat_id)
            .into_iter()
            .filter(|t| !t.is_hidden && !t.name.is_empty())
            .collect();
        topics.sort_by_key(|t| std::cmp::Reverse(t.last_message_id));
        topics
            .into_iter()
            .take(ROW_TOPIC_COUNT)
            .map(|t| RowTopic {
                id: t.forum_topic_id,
                name: if t.is_general {
                    format!("# {}", t.name)
                } else {
                    t.name.clone()
                },
                unread: !matches!(self.topic_badge(chat_id, t), TopicBadge::None),
                icon: if t.is_general {
                    0
                } else {
                    t.icon_custom_emoji_id
                },
            })
            .collect()
    }

    /// Telegram Desktop's topic header while a tab topic is open: the
    /// topic name and "N messages". `None` outside tab chats or topics.
    pub fn subsection_topic_header(&self, chat_id: ChatId) -> Option<(String, String)> {
        if !self.subsection_tabs_used_for(chat_id) {
            return None;
        }
        let topic = self.open_topic_info(chat_id)?;
        let count = self
            .threads
            .topic_histories
            .get(&(chat_id.0, topic.forum_topic_id))
            .map_or(0, |h| h.total_count);
        let line = match count {
            0 => String::new(),
            1 => "1 message".to_string(),
            n => format!("{n} messages"),
        };
        Some((topic.name, line))
    }

    /// The saved tab layout for a chat (Telegram Desktop default: Top).
    pub fn subsection_tabs_mode(&self, chat_id: ChatId) -> SubsectionTabsMode {
        self.settings
            .media_prefs
            .subsection_tabs_modes
            .get(&chat_id.0)
            .copied()
            .unwrap_or_default()
    }

    /// The toggle button: advance Top → Bottom → Left → Top and remember it
    /// for this chat. The caller persists `media_prefs`.
    pub fn cycle_subsection_tabs_mode(&mut self, chat_id: ChatId) -> SubsectionTabsMode {
        let next = self.subsection_tabs_mode(chat_id).next();
        if next == SubsectionTabsMode::default() {
            self.settings
                .media_prefs
                .subsection_tabs_modes
                .remove(&chat_id.0);
        } else {
            self.settings
                .media_prefs
                .subsection_tabs_modes
                .insert(chat_id.0, next);
        }
        next
    }

    /// `updateForumTopicInfo`: rename / icon / closed / hidden, or a new
    /// topic (a bot creating one). New topics go first, as the newest
    /// activity does in Telegram's topic order.
    pub(crate) fn apply_update_forum_topic_info(&mut self, info: ForumTopicInfoUpdate) {
        // Not loaded yet: the first `getForumTopics` brings it.
        self.threads
            .forum_topics
            .update(info.chat_id, |topics| apply_topic_info(topics, info));
    }
}

fn apply_topic_info(topics: &mut Vec<ForumTopic>, info: ForumTopicInfoUpdate) {
    if let Some(topic) = topics
        .iter_mut()
        .find(|t| t.forum_topic_id == info.forum_topic_id)
    {
        topic.name = info.name;
        topic.icon_color = info.icon_color;
        topic.icon_custom_emoji_id = info.icon_custom_emoji_id;
        topic.is_general = info.is_general;
        topic.is_closed = info.is_closed;
        topic.is_hidden = info.is_hidden;
        topic.creation_date = info.creation_date;
        topic.creator = info.creator;
        topic.is_outgoing = info.is_outgoing;
        return;
    }
    let order = topics
        .iter()
        .map(|t| t.order)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    topics.push(ForumTopic {
        forum_topic_id: info.forum_topic_id,
        name: info.name,
        is_general: info.is_general,
        is_closed: info.is_closed,
        is_pinned: false,
        is_hidden: info.is_hidden,
        unread_count: 0,
        order,
        last_message_preview: String::new(),
        last_message: None,
        icon_color: info.icon_color,
        icon_custom_emoji_id: info.icon_custom_emoji_id,
        last_message_id: 0,
        last_read_inbox_message_id: 0,
        notification_settings: Default::default(),
        unread_mention_count: 0,
        unread_reaction_count: 0,
        unread_poll_vote_count: 0,
        creation_date: info.creation_date,
        creator: info.creator,
        is_outgoing: info.is_outgoing,
        draft: None,
    });
}

impl Session {
    /// `updateForumTopic`: pin state, notification settings and the read
    /// position. TDLib sends no per-topic unread count here; the driver
    /// refetches the topic (`getForumTopic`) for TDLib's own count. Reading
    /// up to TDLib's last message clears the badge right away.
    pub(crate) fn apply_update_forum_topic(&mut self, update: ForumTopicUpdate) {
        let found = self.threads.forum_topics.update_topic(
            update.chat_id,
            update.forum_topic_id,
            |topic| {
                topic.is_pinned = update.is_pinned;
                topic.notification_settings = update.notification_settings;
                topic.unread_mention_count = update.unread_mention_count;
                topic.unread_reaction_count = update.unread_reaction_count;
                topic.unread_poll_vote_count = update.unread_poll_vote_count;
                if update.last_read_inbox_message_id > topic.last_read_inbox_message_id {
                    topic.last_read_inbox_message_id = update.last_read_inbox_message_id;
                    settle_topic_unread(topic);
                    trace_topic_unread("updateForumTopic", update.chat_id, topic);
                }
            },
        );
        if found.is_none() {
            return;
        }
        // The topic's draft rides the same update (schema 1.8.68, line
        // 11028); an unsaved composer edit for that topic wins.
        self.set_remote_draft(
            ChatId(update.chat_id),
            crate::composer::DraftTopic::Forum(update.forum_topic_id),
            update.draft,
        );
    }

    /// A new message in a loaded topic list moves the topic up and refreshes
    /// its preview. Unread counts are not guessed locally (own messages,
    /// pending sends and messages read elsewhere would skew them): the
    /// driver refetches the topic from TDLib.
    pub(crate) fn note_forum_topic_message(&mut self, message: &ParsedMessage) {
        let Some(topic_id) = message.topic_id() else {
            return;
        };
        self.threads
            .forum_topics
            .update(message.chat_id.0, |topics| {
                let top = topics.iter().map(|t| t.order).max().unwrap_or(0);
                let Some(topic) = topics.iter_mut().find(|t| t.forum_topic_id == topic_id) else {
                    return;
                };
                // The row describes the newest message only: its text,
                // sender, date and style move together.
                if message.id.0 >= topic.last_message_id {
                    let preview =
                        effective_content(&message.content, message.ephemeral.as_ref()).preview();
                    topic.last_message = Some(TopicLastMessage::of(message, &preview));
                    topic.last_message_preview = preview;
                    topic.last_message_id = message.id.0;
                }
                if !topic.is_pinned && topic.order != top {
                    topic.order = top.saturating_add(1);
                }
            });
    }

    /// A `getForumTopic` answer: TDLib's state for one topic replaces the
    /// cached entry (or adds it).
    pub(crate) fn replace_forum_topic(&mut self, chat_id: ChatId, mut topic: ForumTopic) {
        if !self.threads.forum_topics.contains_key(&chat_id.0) {
            return;
        }
        self.keep_local_topic_drafts(chat_id, std::slice::from_mut(&mut topic));
        // A read position only moves forward, so an answer behind the one
        // held was asked before that read: its count is of messages since
        // read (an own message would keep a badge of 1).
        if let Some(held) = self
            .threads
            .forum_topics
            .topic(chat_id.0, topic.forum_topic_id)
            && held.last_read_inbox_message_id > topic.last_read_inbox_message_id
        {
            topic.last_read_inbox_message_id = held.last_read_inbox_message_id;
            topic.unread_count = held.unread_count;
        }
        settle_topic_unread(&mut topic);
        trace_topic_unread("getForumTopic", chat_id.0, &topic);
        self.threads.forum_topics.update(chat_id.0, |topics| {
            match topics
                .iter_mut()
                .find(|t| t.forum_topic_id == topic.forum_topic_id)
            {
                Some(slot) => *slot = topic,
                None => topics.push(topic),
            }
        });
    }

    /// Optimistic "Mark as read" for one topic (the server's
    /// `updateForumTopic` confirms it).
    pub fn mark_forum_topic_read_locally(&mut self, chat_id: ChatId, forum_topic_id: i32) {
        let marked = self
            .threads
            .forum_topics
            .update_topic(chat_id.0, forum_topic_id, |topic| {
                topic.unread_count = 0;
                topic.last_read_inbox_message_id =
                    topic.last_read_inbox_message_id.max(topic.last_message_id);
                trace_topic_unread("markRead(local)", chat_id.0, topic);
            });
        if marked.is_some() {
            self.touch_unread();
        }
    }
}
