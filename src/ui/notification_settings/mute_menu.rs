//! The per-chat mute menu.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr, tr_with, trn};

impl QuillApp {
    pub(in crate::ui) fn close_mute_menu(&mut self, cx: &mut Context<Self>) {
        self.notify.close_mute();
        cx.notify();
    }

    /// The Mute panel for a chat row's menu: keyed to that chat, whatever
    /// chat is open (tdesktop opens a box for the row's peer).
    pub(in crate::ui) fn open_mute_menu_for(
        &mut self,
        chat_id: ChatId,
        custom: bool,
        cx: &mut Context<Self>,
    ) {
        self.open_mute_menu(cx);
        // box-host: `open_mute_menu` above opened the box; this retargets it.
        self.notify.open_mute(MuteBox {
            target: Some(MuteTarget::Chat(chat_id)),
            section: if custom {
                MuteSection::Custom
            } else {
                MuteSection::SoundPicker
            },
        });
        self.ensure_chat_volume_slider(chat_id, cx);
        cx.notify();
    }

    /// The Notifications panel for a single forum topic
    /// (`setForumTopicNotificationSettings`): opened from the topic context
    /// menu or the topic strip header bell.
    pub(in crate::ui) fn open_mute_menu_for_topic(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        cx: &mut Context<Self>,
    ) {
        self.notify.open_mute(MuteBox {
            target: Some(MuteTarget::ForumTopic {
                chat_id,
                forum_topic_id,
            }),
            section: MuteSection::Collapsed,
        });
        self.open_box(crate::ui::shell::DialogKind::MuteMenu);
        self.queue_mute_time_inputs(cx);
        cx.notify();
    }

    /// The header's Mute: the box is for the chat the header shows, kept
    /// with the box. A chat opened under it (a notification click, another
    /// window) does not retarget it.
    pub(in crate::ui) fn open_mute_menu(&mut self, cx: &mut Context<Self>) {
        let chat = self.session().and_then(|session| session.open_chat_id());
        self.notify.open_mute(MuteBox {
            target: chat.map(MuteTarget::Chat),
            section: MuteSection::Collapsed,
        });
        self.open_box(crate::ui::shell::DialogKind::MuteMenu);
        self.queue_mute_time_inputs(cx);
        if let Some(chat_id) = chat {
            self.ensure_chat_volume_slider(chat_id, cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn apply_forum_topic_mute(
        &mut self,
        chat_id: ChatId,
        forum_topic_id: i32,
        mute_for: i32,
        cx: &mut Context<Self>,
    ) {
        let target = MuteTarget::ForumTopic {
            chat_id,
            forum_topic_id,
        };
        let own_box = self.notify.mute_target() == Some(target);
        if let Some(live) = self.live.as_mut() {
            let result = live
                .driver
                .set_forum_topic_mute_for(chat_id, forum_topic_id, mute_for);
            if result.is_ok() && own_box {
                self.close_mute_menu(cx);
            }
            self.set_note(match result {
                Ok(_) if mute_for == 0 => StatusNote::silent(tr(keys::Q_PREFS_UNMUTING)),
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_MUTING)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_MUTE)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            if own_box {
                self.close_mute_menu(cx);
            }
            self.apply_demo_forum_topic_notification_settings(
                chat_id,
                forum_topic_id,
                |settings| {
                    *settings = settings.clone().with_mute_for(mute_for);
                },
                cx,
            );
            self.set_note(if mute_for == 0 {
                StatusNote::silent(tr(keys::Q_LEFTOVERS_UNMUTED))
            } else {
                StatusNote::silent(tr(keys::Q_LEFTOVERS_MUTED))
            });
            cx.notify();
        }
    }

    fn apply_target_mute(&mut self, target: MuteTarget, mute_for: i32, cx: &mut Context<Self>) {
        match target {
            MuteTarget::Chat(chat_id) => self.apply_chat_mute(chat_id, mute_for, cx),
            MuteTarget::ForumTopic {
                chat_id,
                forum_topic_id,
            } => self.apply_forum_topic_mute(chat_id, forum_topic_id, mute_for, cx),
        }
    }

    pub(in crate::ui) fn apply_chat_mute(
        &mut self,
        chat_id: ChatId,
        mute_for: i32,
        cx: &mut Context<Self>,
    ) {
        // A preset of this chat's own box closes it once the change went
        // out; muting a chat from a row, a swipe or a profile leaves another
        // chat's box open, and a refused send leaves the box to try again.
        let own_box = self.notify.mute_chat() == Some(chat_id);
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.set_chat_mute_for(chat_id, mute_for);
            if result.is_ok() && own_box {
                self.close_mute_menu(cx);
            }
            self.set_note(match result {
                Ok(_) if mute_for == 0 => StatusNote::silent(tr(keys::Q_PREFS_UNMUTING)),
                Ok(_) => StatusNote::silent(tr(keys::Q_PREFS_MUTING)),
                Err(_) => StatusNote::error(tr(keys::Q_PREFS_COULD_NOT_CHANGE_MUTE)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            if own_box {
                self.close_mute_menu(cx);
            }
            self.apply_demo_notification_settings(
                chat_id,
                |settings| {
                    *settings = settings.clone().with_mute_for(mute_for);
                },
                cx,
            );
            self.set_note(if mute_for == 0 {
                StatusNote::silent(tr(keys::Q_LEFTOVERS_UNMUTED))
            } else {
                StatusNote::silent(tr(keys::Q_LEFTOVERS_MUTED))
            });
            cx.notify();
        }
    }

    /// The mute dialog's title: "Notifications", with the chat or topic name.
    pub(in crate::ui) fn mute_menu_title(&self) -> String {
        let base = tr(keys::CHART_TITLE_MUTE);
        match self.notify.mute_target() {
            Some(MuteTarget::ForumTopic {
                chat_id,
                forum_topic_id,
            }) => {
                if let Some(topic) = self
                    .session()
                    .and_then(|s| s.threads.forum_topics.topic(chat_id.0, forum_topic_id))
                {
                    return format!("{base} · {}", topic.name);
                }
                if let Some(chat) = self.session().and_then(|s| s.chats.get(&chat_id.0)) {
                    return format!("{base} · {}", chat.title);
                }
                base.to_string()
            }
            Some(MuteTarget::Chat(chat_id)) => {
                match self.session().and_then(|s| s.chats.get(&chat_id.0)) {
                    Some(chat) => format!("{base} · {}", chat.title),
                    None => base.to_string(),
                }
            }
            None => base.to_string(),
        }
    }

    /// Parity slice: the tdesktop "Mute" submenu is now a per-chat (or per-topic)
    /// notification settings panel — mute presets, message-preview toggle,
    /// notification-sound picker (`getSavedNotificationSounds`), and a link
    /// to the scope defaults dialog. Current state shows in the summary line.
    ///
    /// Phase S1: secret chats additionally show the TGX
    /// `NotificationChannelSecretChat` label with the peer's name.
    pub(in crate::ui) fn mute_menu_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session();
        let target = self.notify.mute_target();
        let open_chat = match target {
            Some(MuteTarget::Chat(id)) => Some(id),
            Some(MuteTarget::ForumTopic { .. }) | None => None,
        };
        let topic_target = match target {
            Some(MuteTarget::ForumTopic {
                chat_id,
                forum_topic_id,
            }) => Some((chat_id, forum_topic_id)),
            _ => None,
        };
        let open_chat_summary: Option<&ChatSummary> =
            open_chat.and_then(|id| session.as_ref()?.chats.get(&id.0));
        let topic_info = topic_target.and_then(|(chat_id, topic_id)| {
            session
                .as_ref()?
                .threads
                .forum_topics
                .topic(chat_id.0, topic_id)
        });
        let chat_settings: ChatNotificationSettings = match (open_chat_summary, topic_info) {
            (_, Some(topic)) => topic.notification_settings.clone(),
            (Some(chat), None) => chat.notification_settings.clone(),
            (None, None) => ChatNotificationSettings::default(),
        };
        let muted = match (open_chat_summary, topic_target, topic_info) {
            (_, Some((chat_id, _)), Some(topic)) => session.as_ref().map_or_else(
                || topic.notification_settings.is_muted(),
                |s| s.effective_forum_topic_muted(chat_id, topic),
            ),
            (Some(chat), None, _) => session
                .as_ref()
                .map_or_else(|| chat_settings.is_muted(), |s| s.effective_muted(chat)),
            _ => chat_settings.is_muted(),
        };
        let muted_forever = match (open_chat_summary, topic_target, topic_info) {
            (_, Some((chat_id, _)), Some(topic)) => session.as_ref().map_or_else(
                || topic.notification_settings.is_muted_forever(),
                |s| s.effective_forum_topic_muted_forever(chat_id, topic),
            ),
            (Some(chat), None, _) => session.as_ref().map_or_else(
                || chat_settings.is_muted_forever(),
                |s| s.effective_muted_forever(chat),
            ),
            _ => chat_settings.is_muted_forever(),
        };
        let preview_on = match (open_chat_summary, topic_target, topic_info) {
            (_, Some((chat_id, _)), Some(topic)) => session.as_ref().map_or(
                topic.notification_settings.use_default_show_preview
                    || topic.notification_settings.show_preview,
                |s| s.effective_forum_topic_preview_allowed(chat_id, topic),
            ),
            (Some(chat), None, _) => session.as_ref().map_or(
                chat_settings.use_default_show_preview || chat_settings.show_preview,
                |s| s.effective_preview_allowed(chat),
            ),
            _ => chat_settings.use_default_show_preview || chat_settings.show_preview,
        };
        let sound_label = self.notification_sound_label(&chat_settings);
        let story_muted = open_chat_summary
            .and_then(|chat| session.as_ref().map(|s| s.effective_story_muted(chat)))
            .unwrap_or(chat_settings.mute_stories);
        let story_poster_on = open_chat_summary
            .and_then(|chat| session.as_ref().map(|s| s.effective_story_poster(chat)))
            .unwrap_or(chat_settings.show_story_poster);
        let story_sound_label = self.story_sound_label(&chat_settings);
        let saved_sounds: Vec<NotificationSound> = session
            .as_ref()
            .map(|s| s.settings.saved_notification_sounds().to_vec())
            .unwrap_or_default();
        let status = tr_with(
            keys::Q_PREFS_SOUND_PREVIEWS,
            &[
                (
                    "is_muted_forever",
                    (if muted {
                        if muted_forever {
                            tr(keys::Q_PREFS_MUTED_FOREVER)
                        } else {
                            tr(keys::NOTIFICATION_EXCEPTIONS_MUTED)
                        }
                    } else {
                        tr(keys::NOTIFICATION_EXCEPTIONS_UNMUTED)
                    }),
                ),
                ("sound_label", &sound_label.to_string()),
                (
                    "if_preview_on_on_else_off",
                    (if preview_on { "on" } else { "off" }),
                ),
            ],
        );

        let presets = [
            (trn(keys::HOURS, 1), MUTE_FOR_1_HOUR),
            (trn(keys::HOURS, 8), MUTE_FOR_8_HOURS),
            (trn(keys::DAYS, 2), MUTE_FOR_2_DAYS),
            (tr(keys::Q_PREFS_FOREVER).to_string(), MUTE_FOREVER),
        ];
        let sound_disabled = !chat_settings.use_default_sound && chat_settings.sound_id == 0;
        let custom_open = self.notify.mute_section() == MuteSection::Custom;
        let mut preset_row = div().id("mute-presets").flex().flex_wrap().gap_1();
        for (label, seconds) in presets {
            preset_row = preset_row.child(
                Button::new(format!("mute-for-{seconds}"))
                    .small()
                    .label(label)
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(target) = target {
                            this.apply_target_mute(target, seconds, cx);
                        }
                    })),
            );
        }

        // tdesktop `menu_mute.cpp`: after the presets come "Custom...",
        // and "Unmute" while muted.
        preset_row = preset_row.child(
            Button::new("mute-custom-toggle")
                .small()
                .label(tr(keys::Q_PREFS_CUSTOM))
                .outline()
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.notify.toggle_mute_section(MuteSection::Custom) {
                        this.reset_mute_time_inputs(window, cx);
                    }
                    cx.notify();
                })),
        );
        if muted {
            preset_row = preset_row.child(
                Button::new("mute-unmute")
                    .small()
                    .label(tr(keys::MUTE_MENU_UNMUTE))
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(target) = target {
                            this.apply_target_mute(target, 0, cx);
                        }
                    })),
            );
        }
        // tdesktop `MuteBox`: the fields, then "Mute" (or "Unmute" at zero).
        let custom_row = custom_open
            .then(|| self.mute_time_value(cx).zip(self.mute_time_fields(cx)))
            .flatten()
            .map(|(custom, fields)| {
                let mute_for = custom.mute_for();
                div()
                    .id("mute-custom")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::MUTE_BOX_TITLE)),
                    )
                    .child(fields)
                    .child(
                        div().flex().child(
                            Button::new("mute-custom-apply")
                                .small()
                                .primary()
                                .label(if mute_for == 0 {
                                    tr(keys::MUTE_MENU_UNMUTE)
                                } else {
                                    tr(keys::MUTE_MENU_MUTE)
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(target) = target {
                                        let mute_for = this
                                            .mute_time_value(cx)
                                            .map_or(0, |custom| custom.mute_for());
                                        this.notify.set_mute_section(MuteSection::Collapsed);
                                        this.apply_target_mute(target, mute_for, cx);
                                    }
                                })),
                        ),
                    )
            });
        let sound_toggle = Button::new("mute-sound-toggle")
            .small()
            .label(quill::mute_menu::sound_toggle_label(sound_disabled))
            .outline()
            .on_click(cx.listener(move |this, _, _, cx| {
                let (use_default, sound_id) = quill::mute_menu::sound_toggle_target(sound_disabled);
                match target {
                    Some(MuteTarget::Chat(chat_id)) => {
                        this.apply_chat_sound(chat_id, use_default, sound_id, cx);
                    }
                    Some(MuteTarget::ForumTopic {
                        chat_id,
                        forum_topic_id,
                    }) => {
                        this.apply_forum_topic_sound(
                            chat_id,
                            forum_topic_id,
                            use_default,
                            sound_id,
                            cx,
                        );
                    }
                    None => {}
                }
            }));

        let mut panel = div()
            .id("mute-menu")
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            )
            // Phase S1: TGX `NotificationChannelSecretChat` — secret chats
            // get their own custom-settings label with the peer's name.
            .when_some(
                open_chat.and_then(|_| Self::secret_notif_label(session)),
                |this, label| {
                    this.child(div().text_xs().text_color(cx.theme().accent).child(label))
                },
            )
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_PREFS_MUTE_FOR_2)),
            )
            .child(preset_row)
            .children(custom_row)
            .child(div().flex().child(sound_toggle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .child(tr(keys::Q_PREFS_SHOW_MESSAGE_PREVIEW_IN_NOTIFICATIONS)),
                    )
                    .child(
                        // Phase 6: kit Switch (was: On/Off ghost button).
                        Switch::new("notif-preview-toggle")
                            .checked(preview_on)
                            .accessibility_label(tr(
                                keys::Q_PREFS_SHOW_MESSAGE_PREVIEW_IN_NOTIFICATIONS,
                            ))
                            .on_click(cx.listener(move |this, &on, _, cx| match target {
                                Some(MuteTarget::Chat(chat_id)) => {
                                    this.apply_chat_preview(chat_id, on, cx);
                                }
                                Some(MuteTarget::ForumTopic {
                                    chat_id,
                                    forum_topic_id,
                                }) => {
                                    this.apply_forum_topic_preview(chat_id, forum_topic_id, on, cx);
                                }
                                None => {}
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(tr_with(
                        keys::Q_PREFS_NOTIFICATION_SOUND,
                        &[("sound_label", &sound_label.to_string())],
                    )))
                    .child(
                        Button::new("notif-sound-picker-toggle")
                            .small()
                            .label(if self.notify.mute_section() == MuteSection::SoundPicker {
                                tr(keys::Q_PREFS_HIDE)
                            } else {
                                tr(keys::Q_PREFS_CHANGE)
                            })
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.notify.toggle_mute_section(MuteSection::SoundPicker)
                                    && let Some(live) = this.live.as_mut()
                                {
                                    let _ = live.driver.maybe_fetch_notification_sounds();
                                }
                                cx.notify();
                            })),
                    ),
            );
        if self.notify.mute_section() == MuteSection::SoundPicker
            && let Some(picker_target) = target.map(|t| match t {
                MuteTarget::Chat(chat_id) => SoundPickerTarget::Chat(chat_id),
                MuteTarget::ForumTopic {
                    chat_id,
                    forum_topic_id,
                } => SoundPickerTarget::ForumTopic {
                    chat_id,
                    forum_topic_id,
                },
            })
        {
            let current = if chat_settings.use_default_sound {
                SoundChoice::Default
            } else if chat_settings.sound_id == 0 {
                SoundChoice::Disabled
            } else {
                SoundChoice::Custom(chat_settings.sound_id)
            };
            panel = panel.child(self.notification_sound_picker(
                cx,
                picker_target,
                current,
                &saved_sounds,
            ));
        }
        if let Some((chat_id, forum_topic_id)) = topic_target {
            let defaults_used = chat_settings == ChatNotificationSettings::default();
            return panel.child(
                div().flex().items_center().justify_between().gap_2().child(
                    Button::new("topic-notif-reset-defaults")
                        .small()
                        .label(tr(keys::Q_PREFS_USE_CHAT_DEFAULTS))
                        .ghost()
                        .disabled(defaults_used)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_forum_topic_reset(chat_id, forum_topic_id, cx);
                        })),
                ),
            );
        }
        if let Some(chat_id) = open_chat {
            panel = panel.children(self.chat_volume_row(chat_id, sound_disabled, cx));
        }
        // Parity slice (`parity:stories-notify-settings`): per-chat story
        // controls — mute toggle, poster toggle, and a story-sound picker
        // reusing the saved-sound picker with a story target.
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .child(tr(keys::Q_PREFS_MUTE_STORY_NOTIFICATIONS)),
                )
                .child(
                    Switch::new("notif-story-mute-toggle")
                        .checked(story_muted)
                        .accessibility_label(tr(keys::Q_PREFS_MUTE_STORY_NOTIFICATIONS))
                        .on_click(cx.listener(move |this, &on, _, cx| {
                            if let Some(chat_id) = open_chat {
                                this.apply_chat_story_mute(chat_id, on, cx);
                            }
                        })),
                ),
        );
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .child(tr(keys::Q_PREFS_SHOW_STORY_POSTER)),
                )
                .child(
                    Switch::new("notif-story-poster-toggle")
                        .checked(story_poster_on)
                        .accessibility_label(tr(keys::Q_PREFS_SHOW_STORY_POSTER))
                        .on_click(cx.listener(move |this, &on, _, cx| {
                            if let Some(chat_id) = open_chat {
                                this.apply_chat_story_poster(chat_id, on, cx);
                            }
                        })),
                ),
        );
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().text_sm().child(tr_with(
                    keys::Q_PREFS_STORY_SOUND,
                    &[("story_sound_label", &story_sound_label.to_string())],
                )))
                .child(
                    Button::new("notif-story-sound-picker-toggle")
                        .small()
                        .label(
                            if self.notify.mute_section() == MuteSection::StorySoundPicker {
                                tr(keys::Q_PREFS_HIDE)
                            } else {
                                tr(keys::Q_PREFS_CHANGE)
                            },
                        )
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this
                                .notify
                                .toggle_mute_section(MuteSection::StorySoundPicker)
                                && let Some(live) = this.live.as_mut()
                            {
                                let _ = live.driver.maybe_fetch_notification_sounds();
                            }
                            cx.notify();
                        })),
                ),
        );
        if self.notify.mute_section() == MuteSection::StorySoundPicker
            && let Some(chat_id) = open_chat
        {
            let current = if chat_settings.use_default_story_sound {
                SoundChoice::Default
            } else if chat_settings.story_sound_id == 0 {
                SoundChoice::Disabled
            } else {
                SoundChoice::Custom(chat_settings.story_sound_id)
            };
            panel = panel.child(self.notification_sound_picker(
                cx,
                SoundPickerTarget::ChatStory(chat_id),
                current,
                &saved_sounds,
            ));
        }
        panel.child(
            Button::new("notif-open-defaults")
                .small()
                .label(tr(keys::Q_PREFS_DEFAULTS_FOR_ALL_CHATS))
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_mute_menu(cx);
                    this.open_notification_settings(cx);
                })),
        )
    }
}
