//! Notification settings and queueing.
use super::*;
use crate::telegram::envelope::MUTE_FOREVER_AFTER_SECONDS;

impl Session {
    /// Parity slice: scope-defaulted settings for a chat's scope — the fetched
    /// `ScopeNotificationSettings`, or the schema defaults while the
    /// `getScopeNotificationSettings` fetch is still in flight. Chats keep
    /// `use_default_*` flags until the user overrides one (Unigram clones
    /// settings and clears the default flag), so the scope values are what
    /// `chatNotificationSettings` means when a flag is set (td_api.tl line
    /// 3348: "If true, the value for the relevant type of chat ... is used
    /// instead of mute_for").
    pub(crate) fn scope_settings_for(
        &self,
        scope: NotificationSettingsScope,
    ) -> ScopeNotificationSettings {
        self.settings
            .scope_notification_settings
            .get(&scope)
            .cloned()
            .unwrap_or_default()
    }

    /// Effective `mute_for` seconds for a chat: `0` for Saved Messages, the
    /// chat's own override when `use_default_mute_for` is cleared, else its
    /// community's override, else the scope default (td_api.tl line 3348).
    pub fn effective_mute_for(&self, chat: &ChatSummary) -> i32 {
        if self.is_saved_messages(chat.id) {
            return 0;
        }
        let settings = &chat.notification_settings;
        if !settings.use_default_mute_for {
            return settings.mute_for;
        }
        if let Some(community) = self.chat_community_notification_settings(chat.id.0)
            && !community.use_default_mute_for
        {
            return community.mute_for;
        }
        let scope = scope_for_chat_kind(&chat.kind);
        self.scope_settings_for(scope).mute_for
    }

    /// Effective mute for UI indicators and toast/sound decisions: the chat's
    /// own exception mute, or the community/scope default when the chat keeps
    /// `use_default_mute_for` (td_api.tl line 3348).
    // Public (not just crate-visible): the `ui` binary crate calls these.
    pub fn effective_muted(&self, chat: &ChatSummary) -> bool {
        self.effective_mute_for(chat) > 0
    }

    /// Whether the chat's effective mute is "Forever" (`> 366 days`).
    pub fn effective_muted_forever(&self, chat: &ChatSummary) -> bool {
        self.effective_mute_for(chat) > MUTE_FOREVER_AFTER_SECONDS
    }

    /// Effective message-preview allowance: the chat's own flag, or the
    /// scope default's `show_preview` when the chat keeps
    /// `use_default_show_preview` (td_api.tl line 3350).
    pub fn effective_preview_allowed(&self, chat: &ChatSummary) -> bool {
        let settings = &chat.notification_settings;
        if !settings.use_default_show_preview {
            return settings.show_preview;
        }
        let scope = scope_for_chat_kind(&chat.kind);
        self.scope_settings_for(scope).show_preview
    }

    /// Effective `mute_for` seconds for one forum topic: the topic's own
    /// exception when `use_default_mute_for` is cleared, otherwise the parent
    /// chat's effective `mute_for`.
    pub fn effective_forum_topic_mute_for(&self, chat_id: ChatId, topic: &ForumTopic) -> i32 {
        if !topic.notification_settings.use_default_mute_for {
            return topic.notification_settings.mute_for;
        }
        self.chats
            .get(&chat_id.0)
            .map_or(0, |chat| self.effective_mute_for(chat))
    }

    /// Effective mute for one forum topic: the topic's own exception when
    /// `use_default_mute_for` is cleared, otherwise the parent chat's
    /// effective mute.
    pub fn effective_forum_topic_muted(&self, chat_id: ChatId, topic: &ForumTopic) -> bool {
        self.effective_forum_topic_mute_for(chat_id, topic) > 0
    }

    /// Whether one forum topic's effective mute is "Forever" (`> 366 days`).
    pub fn effective_forum_topic_muted_forever(&self, chat_id: ChatId, topic: &ForumTopic) -> bool {
        self.effective_forum_topic_mute_for(chat_id, topic) > MUTE_FOREVER_AFTER_SECONDS
    }

    /// Effective message-preview allowance for one forum topic: the topic's
    /// own exception when `use_default_show_preview` is cleared, otherwise
    /// the parent chat's effective setting.
    pub fn effective_forum_topic_preview_allowed(
        &self,
        chat_id: ChatId,
        topic: &ForumTopic,
    ) -> bool {
        if !topic.notification_settings.use_default_show_preview {
            return topic.notification_settings.show_preview;
        }
        self.chats
            .get(&chat_id.0)
            .is_none_or(|chat| self.effective_preview_allowed(chat))
    }

    /// Parity slice (`parity:stories-notify-settings`): effective
    /// story-notification mute — the chat's own flag, or the scope
    /// default's `mute_stories` when the chat keeps
    /// `use_default_mute_stories`.
    pub fn effective_story_muted(&self, chat: &ChatSummary) -> bool {
        let settings = &chat.notification_settings;
        if !settings.use_default_mute_stories {
            return settings.mute_stories;
        }
        if let Some(community) = self.chat_community_notification_settings(chat.id.0)
            && !community.use_default_mute_stories
        {
            return community.mute_stories;
        }
        let scope = scope_for_chat_kind(&chat.kind);
        self.scope_settings_for(scope).mute_stories
    }

    /// Parity slice (`parity:stories-notify-settings`): effective
    /// story-poster allowance — the chat's own flag, or the scope
    /// default's `show_story_poster` when the chat keeps
    /// `use_default_show_story_poster`.
    pub fn effective_story_poster(&self, chat: &ChatSummary) -> bool {
        let settings = &chat.notification_settings;
        if !settings.use_default_show_story_poster {
            return settings.show_story_poster;
        }
        let scope = scope_for_chat_kind(&chat.kind);
        self.scope_settings_for(scope).show_story_poster
    }

    /// Effective "notify about pinned messages" for a chat: its own
    /// `disable_pinned_message_notifications`, or the scope default's when
    /// it keeps `use_default_disable_pinned_message_notifications`.
    pub fn effective_pinned_allowed(&self, chat: &ChatSummary) -> bool {
        let settings = &chat.notification_settings;
        if !settings.use_default_disable_pinned_message_notifications {
            return !settings.disable_pinned_message_notifications;
        }
        let scope = scope_for_chat_kind(&chat.kind);
        !self
            .scope_settings_for(scope)
            .disable_pinned_message_notifications
    }

    /// Phase 8.1: pure notify / don't-notify decision for an `updateNewMessage`,
    /// without the "Desktop notifications" switch (the caller applies it:
    /// tdesktop's alert, flash and bounce, is independent of it). Both the
    /// UI's `app_active` write and the reducer run on the UI thread, so no
    /// locking is needed. Returns `None` when the chat is unknown (no
    /// title, no verified mute/read state) rather than guessing.
    pub(crate) fn notification_decision(&self, message: &ParsedMessage) -> Option<OsNotification> {
        let chat = self.chats.get(&message.chat_id.0)?;
        let chat_muted = self.effective_muted(chat);
        // tdesktop `notificationHeader`: the sender in groups, never in a
        // private chat or for a post signed by the chat itself.
        let sender_name = match (&chat.kind, message.sender) {
            (ChatKind::Private { .. } | ChatKind::Secret { .. }, _) => None,
            (_, Some(MessageSender::Chat { chat_id })) if chat_id == message.chat_id.0 => None,
            (_, sender) => self.sender_name_and_accent(sender).0,
        };
        notify::decide_notify(&notify::NotifyInput {
            message,
            chat_title: Some(&chat.title),
            chat_muted,
            last_read_inbox_message_id: Some(chat.last_read_inbox_message_id),
            // view-in-place: the main window's chat while it is active; a
            // chat window's is `shown_in_active_window`.
            open_chat: self.open_chat_id(),
            app_active: self.app_active,
            shown_in_active_window: self.active_window_chats.contains(&message.chat_id),
            view: self.settings.notify_view,
            sender_name: sender_name.as_deref(),
            pinned_allowed: self.effective_pinned_allowed(chat),
            contact_joined_allowed: !self.settings.disable_contact_registered_notifications,
        })
    }

    /// Parity slice: pure play / don't-play decision for a notification's
    /// sound. Made at message-arrival time, together with the toast decision,
    /// so the sound reflects the mute/focus state the toast was decided on.
    pub(crate) fn notification_sound_for(
        &self,
        chat: &ChatSummary,
    ) -> Option<notify::NotificationSoundKind> {
        // Parity slice: in-app sounds toggle (tdesktop "Play sounds").
        // Client-side preference — when off, no sound is decided for
        // any notification.
        if !self.settings.inapp_sounds_enabled {
            return None;
        }
        let settings = &chat.notification_settings;
        let scope = scope_for_chat_kind(&chat.kind);
        let scope_sound_id = self
            .settings
            .scope_notification_settings
            .get(&scope)
            .map(|s| s.sound_id);
        notify::decide_notification_sound(&notify::SoundInput {
            app_active: self.app_active,
            chat_muted: self.effective_muted(chat),
            use_default_sound: settings.use_default_sound,
            chat_sound_id: settings.sound_id,
            scope_sound_id,
        })
    }

    /// The saved per-chat or per-scope sound volume for a chat's
    /// notification (`notify_volume`), `None` to use the app-wide volume.
    pub fn notification_volume_override(&self, chat_id: ChatId) -> Option<u8> {
        let chat = self.chats.get(&chat_id.0)?;
        crate::notify_volume::override_percent(
            &self.account.0,
            chat_id,
            scope_for_chat_kind(&chat.kind),
        )
    }

    /// The photo a message's notification shows ("Show photo previews").
    pub(crate) fn notification_photo(&self, message: &ParsedMessage) -> Option<crate::ids::FileId> {
        let secret_chat = self
            .chats
            .get(&message.chat_id.0)
            .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
        notify::preview_photo(
            message,
            self.settings.notify_view,
            self.settings.notify_photo_previews,
            secret_chat,
        )
    }

    /// Phase 8.1: append with same-chat burst coalescing; the first
    /// message's sound wins so a burst plays exactly once.
    pub(crate) fn queue_notification_with_sound(
        &mut self,
        notification: OsNotification,
        sound: Option<notify::NotificationSoundKind>,
        photo: Option<crate::ids::FileId>,
    ) {
        self.settings.notified.mark_shown(notification.chat_id);
        notify::coalesce_notification_with_sound(
            &mut self.settings.pending_notifications,
            notification,
            sound,
            photo,
        );
    }

    /// The chat was read (here or elsewhere) or TDLib removed its
    /// notifications: drop what is still queued and ask the UI to
    /// withdraw anything already shown.
    pub(crate) fn clear_chat_notifications(&mut self, chat_id: ChatId) {
        self.settings
            .pending_notifications
            .retain(|queued| queued.chat_id != chat_id);
        self.settings.notified.clear(chat_id);
    }

    /// A new unread reaction on one of our messages: notify when the
    /// reaction settings allow it (`updateReactionNotificationSettings`;
    /// nothing is shown until they have arrived, as their default source
    /// is "none").
    pub(crate) fn queue_reaction_notification(
        &mut self,
        chat_id: ChatId,
        reaction: &crate::telegram::envelope::UnreadReaction,
    ) {
        // tdesktop drops reaction toasts that may not name anyone.
        if !self.settings.desktop_notifications || !self.settings.notify_view.shows_name() {
            return;
        }
        let (Some(settings), Some(chat)) = (
            self.settings.reaction_notification_settings.as_ref(),
            self.chats.get(&chat_id.0),
        ) else {
            return;
        };
        let (sender_name, sender_is_contact) = match reaction.sender {
            Some(MessageSender::User { user_id }) => match self.user(user_id) {
                Some(user) => (Some(user.display_name()), user.is_contact),
                None => (None, false),
            },
            Some(MessageSender::Chat { .. }) | None => (None, false),
        };
        let notification = notify::decide_reaction_notify(&notify::ReactionNotifyInput {
            chat_id,
            chat_title: &chat.title,
            source: settings.message_reaction_source,
            sender_name: sender_name.as_deref(),
            sender_is_contact,
            emoji: reaction.reaction_type.emoji_text(),
            show_preview: settings.show_preview && self.settings.notify_view.shows_text(),
            chat_muted: self.effective_muted(chat),
            app_active: self.app_active,
            // view-in-place: as for messages above.
            open_chat: self.open_chat_id(),
            shown_in_active_window: self.active_window_chats.contains(&chat_id),
        });
        if let Some(notification) = notification {
            // The reaction sound follows `reactionNotificationSettings`:
            // 0 = silent, anything else the default tone.
            let sound =
                (self.settings.inapp_sounds_enabled && settings.sound_id != 0 && !self.app_active)
                    .then_some(notify::NotificationSoundKind::Default);
            self.queue_notification_with_sound(notification, sound, None);
        }
    }
}

impl Session {
    /// A scope's notification settings went out: they show at once, so the
    /// next edit of the scope starts from them and never reverts this one.
    pub fn show_scope_save(
        &mut self,
        scope: NotificationSettingsScope,
        request: RequestId,
        settings: &ScopeNotificationSettings,
    ) {
        let settings_state = &mut self.settings;
        let shown = settings_state
            .scope_notification_settings
            .get(&scope)
            .cloned();
        settings_state
            .scope_saves
            .begin(scope, request, settings.clone(), || shown);
        settings_state
            .scope_notification_settings
            .insert(scope, settings.clone());
    }

    /// A chat's notification settings went out: they show at once, so the
    /// next edit of the chat starts from them (the request carries the
    /// whole object) and never reverts this one.
    pub fn show_chat_save(
        &mut self,
        chat_id: ChatId,
        request: RequestId,
        settings: &ChatNotificationSettings,
    ) {
        let Some(chat) = self.chats.get_mut(&chat_id.0) else {
            return;
        };
        let shown = chat.notification_settings.clone();
        chat.notification_settings = settings.clone();
        self.settings
            .chat_saves
            .begin(chat_id, request, settings.clone(), || Some(shown));
    }

    /// The same for the reaction notification settings.
    pub fn show_reaction_save(
        &mut self,
        request: RequestId,
        settings: &ReactionNotificationSettings,
    ) {
        let shown = self.settings.reaction_notification_settings.clone();
        self.settings
            .reaction_saves
            .begin((), request, settings.clone(), || shown);
        self.settings.reaction_notification_settings = Some(settings.clone());
    }

    /// A save of scope or reaction notification settings answered. When the
    /// last one of a burst was refused the settings from before come back.
    pub(crate) fn settle_notification_save(
        &mut self,
        pending: Option<&PendingRequest>,
        refused: bool,
    ) {
        let Some(pending) = pending else { return };
        match pending.purpose {
            RequestPurpose::SetScopeNotificationSettings => {
                let Some(scope) = pending.scope() else { return };
                if let Some(back) = self
                    .settings
                    .scope_saves
                    .settle(&scope, pending.id, refused)
                {
                    match back {
                        Some(previous) => {
                            self.settings
                                .scope_notification_settings
                                .insert(scope, previous);
                        }
                        None => {
                            self.settings.scope_notification_settings.remove(&scope);
                        }
                    }
                }
            }
            RequestPurpose::SetChatNotificationSettings => {
                let Some(chat_id) = pending.chat_id else {
                    return;
                };
                if let Some(Some(previous)) = self
                    .settings
                    .chat_saves
                    .settle(&chat_id, pending.id, refused)
                    && let Some(chat) = self.chats.get_mut(&chat_id.0)
                {
                    chat.notification_settings = previous;
                }
            }
            RequestPurpose::SetReactionNotificationSettings => {
                if let Some(back) = self
                    .settings
                    .reaction_saves
                    .settle(&(), pending.id, refused)
                {
                    self.settings.reaction_notification_settings = back;
                }
            }
            _ => {}
        }
    }
}
