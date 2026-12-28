//! Connect driver: subsection tabs (bots with topics, forums with tabs) —
//! the tab layout toggle and the tab context menu's topic actions.
use super::*;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::ThreadsPurpose;
use crate::state::{RequestPurpose, RequestRollback};
use crate::subsection_tabs::SubsectionTabsMode;
use crate::telegram::envelope::{
    ChatListPayload, ChatsPayload, GroupsPayload, MessagesPayload, ThreadsPayload, UsersPayload,
};
use crate::telegram::envelope::{ChatNotificationSettings, EnvelopePayload, MUTE_FOREVER};
use crate::telegram::requests::{
    get_forum_topic, set_forum_topic_notification_settings, view_messages,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// The tabs' toggle button: Top → Bottom → Left → Top, saved per chat
    /// with the account's media prefs (`subsectionTabsMode(peerId)` +
    /// `saveSettingsDelayed` in Telegram Desktop).
    pub fn cycle_subsection_tabs_mode(&mut self, chat_id: ChatId) -> SubsectionTabsMode {
        let mode = self.session.cycle_subsection_tabs_mode(chat_id);
        self.save_media_prefs();
        mode
    }

    /// A bot that just turned out to have topics (`updateUser`) or a new
    /// chat (`updateNewChat`): the chat to check after `apply`.
    pub(crate) fn possible_topic_chat(payload: &EnvelopePayload) -> Option<ChatId> {
        match payload {
            EnvelopePayload::Users(UsersPayload::UpdateUser { user_id, user })
                if user.has_topics =>
            {
                Some(ChatId(user_id.0))
            }
            EnvelopePayload::Chats(ChatsPayload::UpdateNewChat { chat_id, .. }) => Some(*chat_id),
            // A chat entering a list (tdesktop preloads the topics of every
            // forum in a chat list).
            EnvelopePayload::ChatList(ChatListPayload::UpdateChatPosition(position)) => {
                Some(position.chat_id)
            }
            // TDLib may send these instead of `updateChatPosition` (schema
            // `updateChatPosition`).
            EnvelopePayload::ChatList(ChatListPayload::UpdateChatLastMessage {
                chat_id, ..
            })
            | EnvelopePayload::Messages(MessagesPayload::UpdateChatDraftMessage {
                chat_id, ..
            }) => Some(*chat_id),
            _ => None,
        }
    }

    /// A supergroup that just turned out to be a forum (`updateSupergroup`,
    /// `getSupergroup`):
    /// the chats backed by it are checked after `apply`.
    pub(crate) fn possible_forum_supergroup(payload: &EnvelopePayload) -> Option<i64> {
        match payload {
            EnvelopePayload::Groups(GroupsPayload::UpdateSupergroup {
                supergroup_id,
                is_forum: true,
                ..
            })
            // The `getSupergroup` answer for a chat whose flag was unknown.
            | EnvelopePayload::Groups(GroupsPayload::Supergroup {
                supergroup_id,
                is_forum: true,
                ..
            }) => Some(*supergroup_id),
            EnvelopePayload::Groups(GroupsPayload::UpdateSupergroup {
                supergroup_id,
                direct_messages: Some(crate::suggested_posts::DirectMessagesRole::Admin),
                ..
            }) => Some(*supergroup_id),
            _ => None,
        }
    }

    /// Load the topic list of a forum (or a bot with topics) as soon as it
    /// is known, so its chat row can list the titles before the chat is
    /// opened (tdesktop `Forum::preloadTopics`). The private chat id of a
    /// bot equals the bot's user id.
    pub(crate) fn maybe_preload_topics(&mut self, chat: Option<ChatId>, supergroup: Option<i64>) {
        // A supergroup's chat id is derived from its id (the bot API id).
        let from_supergroup = supergroup.map(ChatId::from_supergroup);
        for chat_id in chat.into_iter().chain(from_supergroup) {
            self.preload_topics(chat_id);
        }
    }

    /// Every forum already known, once the account is ready: updates that
    /// came before are asked for then.
    pub(crate) fn preload_known_forums(&mut self) {
        let ids: Vec<ChatId> = self.session.chats.keys().map(|id| ChatId(*id)).collect();
        for chat_id in ids {
            self.preload_topics(chat_id);
        }
    }

    /// Each forum is asked once, and only after a request went out (or one is
    /// already on its way). Not ready yet: it is asked later. A TDLib error
    /// is final (tdesktop does not retry either).
    fn preload_topics(&mut self, chat_id: ChatId) {
        self.maybe_preload_direct_topics(chat_id);
        // Forums, and bots with topics, whose topics also fill their row: the
        // chats in a chat list (`history->inChatList()`), and the ones a
        // window shows (a forum not joined yet, or not listed yet).
        let shown = self.session.chat_is_shown(chat_id);
        let wanted = self.session.chats.get(&chat_id.0).is_some_and(|chat| {
            (chat.is_forum_chat() || self.session.bot_topics(chat_id).is_some())
                && (shown
                    || chat.in_main_list()
                    || chat.in_archive()
                    || !chat.folder_positions.is_empty())
        });
        if !wanted || !self.chats_path_active() || self.session.threads.forum_row_asked(chat_id.0) {
            return;
        }
        let _ = self.maybe_fetch_forum_topics(chat_id);
    }

    /// A topic whose TDLib state may have changed: its read position or
    /// settings (`updateForumTopic`), its info (`updateForumTopicInfo`, e.g.
    /// a new topic) or a new message in it. Checked before `apply`.
    pub(crate) fn possible_topic_refresh(payload: &EnvelopePayload) -> Option<(ChatId, i32)> {
        match payload {
            EnvelopePayload::Threads(ThreadsPayload::UpdateForumTopic(update)) => {
                Some((ChatId(update.chat_id), update.forum_topic_id))
            }
            EnvelopePayload::Threads(ThreadsPayload::UpdateForumTopicInfo(info)) => {
                Some((ChatId(info.chat_id), info.forum_topic_id))
            }
            EnvelopePayload::Messages(MessagesPayload::UpdateNewMessage(message)) => {
                message.topic_id().map(|topic| (message.chat_id, topic))
            }
            _ => None,
        }
    }

    /// A topic open in a view but not in its forum's loaded list (which
    /// holds the pages reached) is asked for, so its row and corner counts show.
    pub(crate) fn ask_unlisted_open_topics(&mut self) {
        let unlisted: Vec<(ChatId, i32)> = self
            .session
            .views_shown()
            .filter_map(|view| Some((view.open_chat?, view.open_topic?)))
            .filter(|(chat_id, topic)| {
                self.session
                    .threads
                    .forum_topics
                    .get(&chat_id.0)
                    .is_some_and(|list| list.iter().all(|t| t.forum_topic_id != *topic))
            })
            .collect();
        for target in unlisted {
            self.maybe_refresh_forum_topic(Some(target));
        }
    }

    /// Ask again for the topics that changed while their ask was out, once
    /// its answer is in.
    pub(crate) fn ask_owed_topics(&mut self) {
        for (chat_id, forum_topic_id) in self.session.threads.forum_topics.owed() {
            let purpose = RequestPurpose::Threads(ThreadsPurpose::GetForumTopic { forum_topic_id });
            if self
                .session
                .requests
                .has_purpose_for_chat(purpose, ChatId(chat_id))
            {
                continue;
            }
            self.session
                .threads
                .forum_topics
                .settle_owed(chat_id, forum_topic_id);
            self.maybe_refresh_forum_topic(Some((ChatId(chat_id), forum_topic_id)));
        }
    }

    /// `getForumTopic` for one topic of a loaded topic list, so its unread
    /// count and read position come from TDLib (deduped while in flight).
    pub(crate) fn maybe_refresh_forum_topic(&mut self, target: Option<(ChatId, i32)>) {
        let Some((chat_id, forum_topic_id)) = target else {
            return;
        };
        if !self.chats_path_active() || !self.session.threads.forum_topics.contains_key(&chat_id.0)
        {
            return;
        }
        let purpose = RequestPurpose::Threads(ThreadsPurpose::GetForumTopic { forum_topic_id });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            // The answer on its way may predate what changed.
            self.session
                .threads
                .forum_topics
                .owe_refresh(chat_id.0, forum_topic_id);
            return;
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if self
            .sender
            .send_json(&get_forum_topic(extra, chat_id, forum_topic_id))
            .is_err()
        {
            self.session.requests.take(extra);
        }
    }

    /// Tab menu "Mark as read": `viewMessages` on the topic's last message
    /// with `messageSourceForumTopicHistory` and `force_read`.
    pub fn mark_forum_topic_read(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_has_topics(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(last) = self
            .session
            .threads
            .forum_topics
            .get(&chat_id.0)
            .and_then(|topics| topics.iter().find(|t| t.forum_topic_id == forum_topic_id))
            .map(|topic| topic.last_message_id)
            .filter(|id| *id != 0)
        else {
            return Ok(None);
        };
        let purpose = RequestPurpose::Threads(ThreadsPurpose::ReadForumTopic { forum_topic_id });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&view_messages(
            extra,
            chat_id,
            &[MessageId(last)],
            "messageSourceForumTopicHistory",
            true,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session
            .mark_forum_topic_read_locally(chat_id, forum_topic_id);
        Ok(Some(extra))
    }

    /// Tab menu Mute / Unmute: `setForumTopicNotificationSettings` with the
    /// topic's current settings and only `mute_for` changed.
    pub fn set_forum_topic_muted(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        muted: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.set_forum_topic_mute_for(
            chat_id,
            forum_topic_id,
            if muted { MUTE_FOREVER } else { 0 },
        )
    }

    /// Set a forum topic's mute duration (`setForumTopicNotificationSettings`),
    /// preserving sound and preview settings.
    pub fn set_forum_topic_mute_for(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        mute_for: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.update_forum_topic_notifications(chat_id, forum_topic_id, |settings| {
            *settings = settings.clone().with_mute_for(mute_for);
        })
    }

    /// Set a forum topic's notification sound (`setForumTopicNotificationSettings`).
    pub fn set_forum_topic_sound(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        use_default_sound: bool,
        sound_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.update_forum_topic_notifications(chat_id, forum_topic_id, |settings| {
            settings.use_default_sound = use_default_sound;
            settings.sound_id = sound_id;
        })
    }

    /// Set a forum topic's message-preview exception (`setForumTopicNotificationSettings`).
    pub fn set_forum_topic_show_preview(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        show_preview: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.update_forum_topic_notifications(chat_id, forum_topic_id, |settings| {
            settings.use_default_show_preview = false;
            settings.show_preview = show_preview;
        })
    }

    /// Reset a forum topic's notification settings to the chat defaults
    /// (`setForumTopicNotificationSettings` with every `use_default_*` flag).
    pub fn reset_forum_topic_notification_settings(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.update_forum_topic_notifications(chat_id, forum_topic_id, |settings| {
            *settings = ChatNotificationSettings::default();
        })
    }

    fn update_forum_topic_notifications(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        mutate: impl FnOnce(&mut ChatNotificationSettings),
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_has_topics(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some((settings, previous)) =
            self.session
                .threads
                .forum_topics
                .update_topic(chat_id.0, forum_topic_id, |topic| {
                    let previous = topic.notification_settings.clone();
                    mutate(&mut topic.notification_settings);
                    (topic.notification_settings.clone(), previous)
                })
        else {
            return Ok(None);
        };
        let purpose = RequestPurpose::Threads(ThreadsPurpose::SetForumTopicNotificationSettings {
            forum_topic_id,
        });
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&set_forum_topic_notification_settings(
                extra,
                chat_id,
                forum_topic_id,
                &settings,
            ))
        {
            self.session.requests.take(extra);
            self.session
                .threads
                .forum_topics
                .update_topic(chat_id.0, forum_topic_id, |topic| {
                    topic.notification_settings = previous;
                });
            return Err(err);
        }
        // A refusal restores the topic's settings (`restore_optimistic`).
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::ForumTopicMute {
                chat_id: chat_id.0,
                forum_topic_id,
                previous,
                shown: settings,
            });
        }
        Ok(Some(extra))
    }
}
