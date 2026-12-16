//! Per-chat sound, preview and story settings, and the sound picker.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Parity slice: current sound choice for a chat, for the notifications
    /// panel summary and picker checkmarks.
    pub(in crate::ui) fn notification_sound_label(
        &self,
        settings: &ChatNotificationSettings,
    ) -> String {
        if settings.use_default_sound {
            return tr(keys::SETTINGS_NOTIFICATIONS_DISPLAY_DEFAULT).to_string();
        }
        if settings.sound_id == 0 {
            return tr(keys::SETTINGS_NO_BLOCKED_USERS).to_string();
        }
        self.session()
            .and_then(|s| {
                s.settings
                    .saved_notification_sounds()
                    .iter()
                    .find(|sound| sound.id == settings.sound_id)
                    .map(|sound| sound.title.clone())
            })
            .unwrap_or_else(|| tr(keys::Q_PREFS_CUSTOM_2).to_string())
    }

    /// Parity slice (`parity:stories-notify-settings`): current story-sound
    /// choice for a chat, for the notifications panel summary and picker
    /// checkmarks.
    pub(in crate::ui) fn story_sound_label(&self, settings: &ChatNotificationSettings) -> String {
        if settings.use_default_story_sound {
            return tr(keys::SETTINGS_NOTIFICATIONS_DISPLAY_DEFAULT).to_string();
        }
        if settings.story_sound_id == 0 {
            return tr(keys::SETTINGS_NO_BLOCKED_USERS).to_string();
        }
        self.session()
            .and_then(|s| {
                s.settings
                    .saved_notification_sounds()
                    .iter()
                    .find(|sound| sound.id == settings.story_sound_id)
                    .map(|sound| sound.title.clone())
            })
            .unwrap_or_else(|| tr(keys::Q_PREFS_CUSTOM_2).to_string())
    }

    /// Parity slice: apply a sound choice to the open chat
    /// (`setChatNotificationSettings`).
    pub(in crate::ui) fn apply_chat_sound(
        &mut self,
        chat_id: ChatId,
        use_default_sound: bool,
        sound_id: i64,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live
                .driver
                .set_chat_sound(chat_id, use_default_sound, sound_id);
            // The picker closes once the change went out; a refusal leaves
            // it open to choose again.
            if result.is_ok() {
                self.notify.collapse_mute_section(MuteSection::SoundPicker);
            }
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_SOUND_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_SOUND)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.notify.collapse_mute_section(MuteSection::SoundPicker);
            self.apply_demo_notification_settings(
                chat_id,
                |settings| {
                    settings.use_default_sound = use_default_sound;
                    settings.sound_id = sound_id;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(keys::Q_PREFS_SOUND_UPDATED_2)));
            cx.notify();
        }
    }

    /// Apply a sound choice to a forum topic (`setForumTopicNotificationSettings`).
    pub(in crate::ui) fn apply_forum_topic_sound(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        use_default_sound: bool,
        sound_id: i64,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.set_forum_topic_sound(
                chat_id,
                forum_topic_id,
                use_default_sound,
                sound_id,
            );
            if result.is_ok() {
                self.notify.collapse_mute_section(MuteSection::SoundPicker);
            }
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_SOUND_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_SOUND)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.notify.collapse_mute_section(MuteSection::SoundPicker);
            self.apply_demo_forum_topic_notification_settings(
                chat_id,
                forum_topic_id,
                |settings| {
                    settings.use_default_sound = use_default_sound;
                    settings.sound_id = sound_id;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(keys::Q_PREFS_SOUND_UPDATED_2)));
            cx.notify();
        }
    }

    /// Apply a message-preview exception to a forum topic
    /// (`setForumTopicNotificationSettings`).
    pub(in crate::ui) fn apply_forum_topic_preview(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        show_preview: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result =
                live.driver
                    .set_forum_topic_show_preview(chat_id, forum_topic_id, show_preview);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_PREVIEW_SETTING_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_PREVIEW)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.apply_demo_forum_topic_notification_settings(
                chat_id,
                forum_topic_id,
                |settings| {
                    settings.use_default_show_preview = false;
                    settings.show_preview = show_preview;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(
                keys::Q_PREFS_PREVIEW_SETTING_UPDATED_2,
            )));
            cx.notify();
        }
    }

    /// Reset a forum topic's notification settings to the chat defaults.
    pub(in crate::ui) fn apply_forum_topic_reset(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live
                .driver
                .reset_forum_topic_notification_settings(chat_id, forum_topic_id);
            if result.is_ok() {
                self.notify.set_mute_section(MuteSection::Collapsed);
            }
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_NOTIFICATION_SETTINGS_RESET)),
                Err(_) => {
                    StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_RESET_NOTIFICATION_SETTINGS))
                }
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.notify.set_mute_section(MuteSection::Collapsed);
            self.apply_demo_forum_topic_notification_settings(
                chat_id,
                forum_topic_id,
                |settings| {
                    *settings = ChatNotificationSettings::default();
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(
                keys::Q_PREFS_NOTIFICATION_SETTINGS_RESET,
            )));
            cx.notify();
        }
    }

    /// Parity slice: apply a notification-settings exception to a story-mute
    /// or message-preview target...
    pub(in crate::ui) fn apply_chat_preview(
        &mut self,
        chat_id: ChatId,
        show_preview: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.set_chat_show_preview(chat_id, show_preview);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_PREVIEW_SETTING_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_PREVIEW)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.apply_demo_notification_settings(
                chat_id,
                |settings| {
                    settings.use_default_show_preview = false;
                    settings.show_preview = show_preview;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(
                keys::Q_PREFS_PREVIEW_SETTING_UPDATED_2,
            )));
            cx.notify();
        }
    }

    /// Parity slice (`parity:stories-notify-settings`): apply a
    /// story-mute exception to the open chat (`setChatNotificationSettings`).
    pub(in crate::ui) fn apply_chat_story_mute(
        &mut self,
        chat_id: ChatId,
        mute_stories: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.set_chat_story_mute(chat_id, mute_stories);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_STORY_MUTE_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_STORY_MUTE)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.apply_demo_notification_settings(
                chat_id,
                |settings| {
                    settings.use_default_mute_stories = false;
                    settings.mute_stories = mute_stories;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(keys::Q_PREFS_STORY_MUTE_UPDATED_2)));
            cx.notify();
        }
    }

    /// Parity slice (`parity:stories-notify-settings`): apply a
    /// story-poster exception to the open chat (`setChatNotificationSettings`).
    pub(in crate::ui) fn apply_chat_story_poster(
        &mut self,
        chat_id: ChatId,
        show_story_poster: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live
                .driver
                .set_chat_story_poster(chat_id, show_story_poster);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_STORY_POSTER_SETTING_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_STORY_POSTER_2)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.apply_demo_notification_settings(
                chat_id,
                |settings| {
                    settings.use_default_show_story_poster = false;
                    settings.show_story_poster = show_story_poster;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(
                keys::Q_PREFS_STORY_POSTER_SETTING_UPDATED_2,
            )));
            cx.notify();
        }
    }

    /// Parity slice (`parity:stories-notify-settings`): apply a story-sound
    /// choice to the open chat (`setChatNotificationSettings`).
    pub(in crate::ui) fn apply_chat_story_sound(
        &mut self,
        chat_id: ChatId,
        use_default_story_sound: bool,
        story_sound_id: i64,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result =
                live.driver
                    .set_chat_story_sound(chat_id, use_default_story_sound, story_sound_id);
            if result.is_ok() {
                self.notify
                    .collapse_mute_section(MuteSection::StorySoundPicker);
            }
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_STORY_SOUND_UPDATED)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_STORY_SOUND)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.notify
                .collapse_mute_section(MuteSection::StorySoundPicker);
            self.apply_demo_notification_settings(
                chat_id,
                |settings| {
                    settings.use_default_story_sound = use_default_story_sound;
                    settings.story_sound_id = story_sound_id;
                },
                cx,
            );
            self.set_note(StatusNote::silent(tr(keys::Q_PREFS_STORY_SOUND_UPDATED_2)));
            cx.notify();
        }
    }

    /// Parity slice: preview a saved notification sound immediately — play
    /// the MP3 when local, otherwise download it and play on completion
    /// (via `Session::pending_sound_plays`).
    pub(in crate::ui) fn preview_saved_sound(&mut self, sound_id: i64) {
        let sound = match self.live.as_mut() {
            Some(live) => crate::ui::audio::notification_sound(
                live.driver
                    .resolve_notification_sound(NotificationSoundKind::Custom(sound_id)),
            ),
            // Screenshot demo: no TDLib files exist — the tone stands in.
            None => Some(crate::ui::audio::NotificationSound::DefaultTone),
        };
        if let Some(sound) = sound {
            self.delivery.notification_sounds.play(sound);
        }
    }

    /// Parity slice: the saved-sound picker shared by the per-chat panel and
    /// the scope defaults dialog. `getSavedNotificationSounds` says: "If a
    /// sound isn't in the list, then default sound needs to be used" — so
    /// Default / None are always offered first.
    pub(in crate::ui) fn notification_sound_picker(
        &self,
        cx: &mut Context<Self>,
        target: SoundPickerTarget,
        current: SoundChoice,
        saved_sounds: &[NotificationSound],
    ) -> AnyElement {
        let list_id = match target {
            SoundPickerTarget::Chat(_) | SoundPickerTarget::ForumTopic { .. } => {
                "notif-sound-list".to_string()
            }
            SoundPickerTarget::ChatStory(_) => "notif-story-sound-list".to_string(),
            SoundPickerTarget::Scope(scope) => format!("scope-sound-list-{scope:?}"),
            SoundPickerTarget::Reaction => "reaction-sound-list".to_string(),
        };
        let list_id_text = list_id.clone();
        let mut list = div().id(list_id).flex().flex_col().gap_1().py_1();
        list = list.child(self.sound_picker_row(
            cx,
            target,
            SoundChoice::Default,
            current,
            tr(keys::SETTINGS_NOTIFICATIONS_DISPLAY_DEFAULT),
            tr(keys::Q_PREFS_QUILL_DEFAULT_TONE),
            None,
        ));
        list = list.child(self.sound_picker_row(
            cx,
            target,
            SoundChoice::Disabled,
            current,
            tr(keys::SETTINGS_NO_BLOCKED_USERS),
            tr(keys::Q_PREFS_NO_SOUND),
            None,
        ));
        for sound in saved_sounds {
            let subtitle = tr_with(
                keys::Q_PREFS_S,
                &[
                    ("title", &sound.title.to_string()),
                    ("max", &(sound.duration.max(0)).to_string()),
                ],
            );
            list = list.child(self.sound_picker_row(
                cx,
                target,
                SoundChoice::Custom(sound.id),
                current,
                &sound.title,
                &subtitle,
                Some(sound.id),
            ));
        }
        for part in self.tone_upload_footer(cx, target, &list_id_text) {
            list = list.child(part);
        }
        list.into_any_element()
    }

    /// Parity slice: one row of the sound picker. The `▶` preview button
    /// plays the sound without selecting it.
    pub(in crate::ui) fn sound_picker_row(
        &self,
        cx: &mut Context<Self>,
        target: SoundPickerTarget,
        choice: SoundChoice,
        current: SoundChoice,
        title: &str,
        subtitle: &str,
        preview_sound_id: Option<i64>,
    ) -> AnyElement {
        let selected = choice == current;
        let row_id = match (target, choice) {
            (
                SoundPickerTarget::Chat(_) | SoundPickerTarget::ForumTopic { .. },
                SoundChoice::Default,
            ) => "sound-pick-chat-default",
            (
                SoundPickerTarget::Chat(_) | SoundPickerTarget::ForumTopic { .. },
                SoundChoice::Disabled,
            ) => "sound-pick-chat-none",
            (
                SoundPickerTarget::Chat(_) | SoundPickerTarget::ForumTopic { .. },
                SoundChoice::Custom(_),
            ) => "sound-pick-chat-custom",
            (SoundPickerTarget::ChatStory(_), SoundChoice::Default) => {
                "sound-pick-chat-story-default"
            }
            (SoundPickerTarget::ChatStory(_), SoundChoice::Disabled) => {
                "sound-pick-chat-story-none"
            }
            (SoundPickerTarget::ChatStory(_), SoundChoice::Custom(_)) => {
                "sound-pick-chat-story-custom"
            }
            (SoundPickerTarget::Scope(_), SoundChoice::Default) => "sound-pick-scope-default",
            (SoundPickerTarget::Scope(_), SoundChoice::Disabled) => "sound-pick-scope-none",
            (SoundPickerTarget::Scope(_), SoundChoice::Custom(_)) => "sound-pick-scope-custom",
            (SoundPickerTarget::Reaction, SoundChoice::Default) => "sound-pick-reaction-default",
            (SoundPickerTarget::Reaction, SoundChoice::Disabled) => "sound-pick-reaction-none",
            (SoundPickerTarget::Reaction, SoundChoice::Custom(_)) => "sound-pick-reaction-custom",
        };
        let mut row = div()
            .id(format!("{row_id}-row"))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .role(gpui_kit::Role::Button)
            .aria_label(format!(
                "{title}{}",
                if selected {
                    tr(keys::Q_PREFS_SELECTED)
                } else {
                    ""
                }
            ))
            .tab_index(0)
            .cursor_pointer()
            .hover(|style| style.bg(cx.theme().accent.opacity(0.08)))
            .child(
                // Phase 6: kit Radio as the selection indicator (was: a "✓ "
                // prefix on the title). The whole row stays the click
                // target, exactly as before — the radio is display-only.
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Radio::new(format!("{row_id}-radio")).checked(selected))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().child(title.to_string()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(subtitle.to_string()),
                            ),
                    ),
            );
        if let Some(sound_id) = preview_sound_id {
            row = row.child(
                Button::new((row_id, sound_id as u64))
                    .small()
                    .label("▶")
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.preview_saved_sound(sound_id);
                    })),
            );
        }
        let row = row.on_click(cx.listener(move |this, _, _, cx| {
            this.apply_sound_choice(target, choice, cx);
        }));
        match preview_sound_id {
            Some(sound_id) => self.with_tone_menu(cx, row, sound_id),
            None => row.into_any_element(),
        }
    }

    /// Parity slice: apply a picker choice to its target.
    pub(in crate::ui) fn apply_sound_choice(
        &mut self,
        target: SoundPickerTarget,
        choice: SoundChoice,
        cx: &mut Context<Self>,
    ) {
        match target {
            SoundPickerTarget::Chat(chat_id) => {
                let (use_default_sound, sound_id) = sound_choice_fields(choice);
                self.apply_chat_sound(chat_id, use_default_sound, sound_id, cx);
            }
            SoundPickerTarget::ForumTopic {
                chat_id,
                forum_topic_id,
            } => {
                let (use_default_sound, sound_id) = sound_choice_fields(choice);
                self.apply_forum_topic_sound(
                    chat_id,
                    forum_topic_id,
                    use_default_sound,
                    sound_id,
                    cx,
                );
            }
            // Parity slice (`parity:stories-notify-settings`): story sound
            // follows the same Default / None / custom shape as the message
            // sound (schema line 3350).
            SoundPickerTarget::ChatStory(chat_id) => {
                let (use_default_story_sound, story_sound_id) = sound_choice_fields(choice);
                self.apply_chat_story_sound(chat_id, use_default_story_sound, story_sound_id, cx);
            }
            SoundPickerTarget::Scope(scope) => {
                let sound_id = match choice {
                    // Scope `-1` = app-dependent default (schema line 3368).
                    SoundChoice::Default => -1,
                    SoundChoice::Disabled => 0,
                    SoundChoice::Custom(id) => id,
                };
                self.apply_scope_sound(scope, sound_id, cx);
            }
            SoundPickerTarget::Reaction => {
                let sound_id = match choice {
                    // Reaction `-1` = app-dependent default (schema line 3394).
                    SoundChoice::Default => -1,
                    SoundChoice::Disabled => 0,
                    SoundChoice::Custom(id) => id,
                };
                self.apply_reaction_sound(sound_id, cx);
            }
        }
    }
}

fn sound_choice_fields(choice: SoundChoice) -> (bool, i64) {
    match choice {
        SoundChoice::Default => (true, 0),
        SoundChoice::Disabled => (false, 0),
        SoundChoice::Custom(id) => (false, id),
    }
}
