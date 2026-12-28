//! Methods moved out of `appearance.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::status_note::{NoteClick, StatusNote};
use gpui_kit::component::color_picker::ColorSelect;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use quill::lang::{keys, tr};

/// The re-reads of the link handler after "Make Quill the default", while
/// the system's confirmation is awaited. The task is owned here: another
/// click replaces it, leaving the System page (or closing Settings) drops
/// it, and it ends by itself after the last re-read.
#[derive(Default)]
pub(in crate::ui) enum LinkHandlerRecheck {
    #[default]
    Idle,
    Rechecking {
        _task: Task<()>,
    },
}

/// The Custom accent field. Its value follows the accent the applied theme
/// has: a theme or accent change elsewhere (the other theme's tile, a preset
/// circle) moves the field when it is drawn, without a change event.
#[derive(IntoElement)]
pub(in crate::ui) struct AccentSelect {
    picker: Entity<ColorPickerState>,
    accent: Option<u32>,
    featured: Vec<Hsla>,
}

impl AccentSelect {
    pub(in crate::ui) fn new(
        picker: &Entity<ColorPickerState>,
        accent: Option<u32>,
        featured: Vec<Hsla>,
    ) -> Self {
        Self {
            picker: picker.clone(),
            accent,
            featured,
        }
    }
}

impl RenderOnce for AccentSelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = self.picker.read(cx).value().map(accent_rgb_from);
        if shown != self.accent {
            let accent = self.accent;
            self.picker.update(cx, |picker, cx| match accent {
                Some(color) => picker.set_value(Hsla::from(rgb(color)), window, cx),
                None => picker.clear_value(window, cx),
            });
        }
        ColorSelect::new(&self.picker)
            .featured_colors(self.featured)
            .placeholder(tr(keys::Q_MISC_CUSTOM))
            .accessibility_label(tr(keys::Q_MISC_CUSTOM_ACCENT_COLOR))
            .w(px(150.))
    }
}

impl QuillApp {
    /// The custom accent field's state, showing the old single
    /// `accent_rgb` when there is one (else empty, with its placeholder).
    /// A committed color is limited like tdesktop's
    /// (`limit_custom_accent`) and becomes the accent of the built-in
    /// theme on screen.
    pub(in crate::ui) fn new_accent_picker(
        accent_rgb: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ColorPickerState> {
        let picker = cx.new(|cx| {
            let state = ColorPickerState::new(window, cx);
            if accent_rgb == 0 {
                state
            } else {
                state.default_value(Hsla::from(rgb(accent_rgb)))
            }
        });
        cx.subscribe_in(
            &picker,
            window,
            |this, picker, event: &ColorPickerEvent, window, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                let limited = limit_custom_accent(*color, cx.theme().is_dark());
                if limited != *color {
                    picker.update(cx, |picker, cx| picker.set_value(limited, window, cx));
                }
                let value = accent_rgb_from(limited);
                // The accent of the built-in theme on screen (custom
                // themes take no accent, as in tdesktop).
                if let Some(theme) = this.applied_builtin_theme() {
                    this.set_theme_accent(theme, value, cx);
                }
            },
        )
        .detach();
        picker
    }

    /// Keep the Interface scale slider synced with `self.appearance.interface_scale_pct`.
    pub(in crate::ui) fn sync_scale_slider(&mut self, cx: &mut Context<Self>) {
        let current = quill::settings::clamp_interface_scale(self.appearance.interface_scale_pct);
        if self
            .preferences
            .scale_slider
            .as_ref()
            .is_some_and(|(last, _)| *last == current)
        {
            return;
        }
        let slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(quill::settings::INTERFACE_SCALE_MIN))
                .max(f32::from(quill::settings::INTERFACE_SCALE_MAX))
                .step(1.0)
                .default_value(f32::from(current))
        });
        cx.subscribe(&slider, |this, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let pct = quill::settings::clamp_interface_scale(value.end().round() as u16);
            if let Some((last, _)) = this.preferences.scale_slider.as_mut() {
                *last = pct;
            }
            if this.appearance.interface_scale_pct != pct {
                this.set_appearance(cx, |a| a.interface_scale_pct = pct);
            }
        })
        .detach();
        self.preferences.scale_slider = Some((current, slider));
    }

    /// "Interface scale" (Settings > Appearance). Zooms whole windows via
    /// `ui::interface_zoom` (75–300% in 1% steps), applied live.
    pub(in crate::ui) fn appearance_scale_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = quill::settings::clamp_interface_scale(self.appearance.interface_scale_pct);
        let mut body = div().flex().flex_col().gap_2();
        if let Some((_, slider)) = self.preferences.scale_slider.as_ref() {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            Slider::new(slider)
                                .bg(cx.theme().primary)
                                .accessibility_label(tr(keys::Q_PREFS_INTERFACE_SCALE)),
                        ),
                    )
                    .child(
                        div()
                            .id("appearance-scale-value")
                            .min_w(px(46.))
                            .text_right()
                            .text_sm()
                            .font_medium()
                            .text_color(cx.theme().foreground)
                            .child(format!("{current}%")),
                    ),
            );
        }
        let mut presets = div().flex().flex_wrap().gap_2().items_center();
        for pct in [75u16, 100, 120, 125, 150, 200] {
            presets = presets.child(self.appearance_chip(
                format!("appearance-scale-{pct}"),
                format!("{pct}%"),
                current == pct,
                cx,
                move |this, cx| this.set_appearance(cx, |a| a.interface_scale_pct = pct),
            ));
        }
        body = body.child(presets);
        self.setting_spot(
            &["appearance.interface_scale"],
            self.appearance_section(
                cx,
                tr(keys::Q_PREFS_INTERFACE_SCALE),
                tr(keys::Q_PREFS_SCALES_THE_WHOLE_INTERFACE_APPLIED),
                body.into_any_element(),
            ),
            cx,
        )
    }

    pub(in crate::ui) fn appearance_wallpaper_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let disabled = self.appearance.disable_chat_wallpaper;
        let current = self.appearance.wallpaper.color();
        let mut row = div()
            .flex()
            .gap_2()
            .items_center()
            .when(disabled, |this| this.opacity(0.5))
            .child(self.appearance_chip(
                "appearance-wallpaper-default",
                tr(keys::Q_PREFS_DEFAULT),
                current.is_none(),
                cx,
                |this, cx| {
                    this.set_appearance(cx, |a| {
                        a.wallpaper = quill::settings::WallpaperSource::Theme;
                        a.disable_chat_wallpaper = false;
                    })
                },
            ));
        for &(color, name) in WALLPAPER_PRESETS {
            row = row.child(self.appearance_swatch(
                format!("appearance-wallpaper-{color:06x}"),
                color,
                tr(name),
                current == Some(color),
                cx,
                move |this, cx| {
                    this.set_appearance(cx, |a| {
                        a.wallpaper = quill::settings::WallpaperSource::Color(color);
                        a.disable_chat_wallpaper = false;
                    })
                },
            ));
        }
        let toggle = self.setting_spot(
            &["appearance.disable_chat_wallpaper"],
            self.appearance_toggle_section(
                cx,
                tr(keys::Q_PREFS_DISABLE_CHAT_WALLPAPERS),
                tr(keys::Q_PREFS_DISABLE_CHAT_WALLPAPERS_HINT),
                Switch::new("appearance-disable-wallpaper")
                    .checked(disabled)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        let on = *checked;
                        this.set_appearance(cx, |a| a.disable_chat_wallpaper = on);
                    }))
                    .into_any_element(),
            ),
            cx,
        );
        let body = div().flex().flex_col().gap_3().child(toggle).child(row);
        self.setting_spot(
            &["appearance.wallpaper"],
            self.appearance_section(
                cx,
                tr(keys::Q_PREFS_CHAT_WALLPAPER),
                tr(keys::Q_PREFS_SOLID_COLOR_BEHIND_THE_MESSAGE),
                body.into_any_element(),
            ),
            cx,
        )
    }

    pub(in crate::ui) fn appearance_font_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let size = self.appearance.font_size_px;
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("appearance-font-down")
                    .label(tr(keys::Q_PREFS_A))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.bump_font_size(cx, -1))),
            )
            .child(
                div()
                    .text_sm()
                    .min_w(px(56.))
                    .text_center()
                    .child(format!("{size}px")),
            )
            .child(
                Button::new("appearance-font-up")
                    .label(tr(keys::Q_PREFS_A_2))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.bump_font_size(cx, 1))),
            );
        self.setting_spot(
            &["appearance.text_size"],
            self.appearance_section(
                cx,
                tr(keys::Q_PREFS_MESSAGE_TEXT_SIZE),
                tr(keys::Q_PREFS_CHAT_MESSAGE_TEXT_12_20),
                control.into_any_element(),
            ),
            cx,
        )
    }

    pub(in crate::ui) fn appearance_bubble_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let bubbles = self.appearance.bubbles;
        // kit Phase 6 style: a kit RadioGroup (was: hand-rolled chips).
        let control = RadioGroup::horizontal("appearance-style")
            .selected_index(Some(if bubbles { 0 } else { 1 }))
            .children([
                Radio::new("appearance-style-bubbles").label(tr(keys::Q_PREFS_BUBBLES)),
                Radio::new("appearance-style-plain").label(tr(keys::Q_PREFS_PLAIN)),
            ])
            .on_click(cx.listener(|this, &ix, _, cx| {
                this.set_appearance(cx, |a| a.bubbles = ix == 0);
            }));
        self.setting_spot(
            &["appearance.chat_style"],
            self.appearance_section(
                cx,
                tr(keys::Q_PREFS_CHAT_STYLE),
                tr(keys::Q_PREFS_BUBBLES_OR_PLAIN_ROWS_WITHOUT),
                control.into_any_element(),
            ),
            cx,
        )
    }

    /// A labeled toggle row: title + hint on the left, kit `Switch` on
    /// the right (the data-storage dialog pattern).
    pub(in crate::ui) fn appearance_switch_row(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        title: &str,
        hint: &str,
        checked: bool,
        on_change: impl Fn(&mut AppearancePrefs, bool) + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_sm().child(title.to_string()))
                    .when(!hint.is_empty(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(hint.to_string()),
                        )
                    }),
            )
            .child(
                Switch::new(id)
                    .checked(checked)
                    .accessibility_label(title)
                    .on_click(cx.listener(move |this, &on, _, cx| {
                        this.set_appearance(cx, |a| on_change(a, on));
                    })),
            )
            .into_any_element()
    }

    /// Slice chatlist-list-style: chat-list row style — preview line
    /// count (kit RadioGroup, like the theme/chat-style sections), media
    /// icons and formatted preview text (kit Switch rows).
    pub(in crate::ui) fn appearance_chat_list_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let lines = self.appearance.preview_lines;
        // kit Phase 6 style: a kit RadioGroup (was: hand-rolled chips).
        let control = RadioGroup::horizontal("appearance-chat-list-lines")
            .selected_index(Some(if lines >= 3 { 1 } else { 0 }))
            .children([
                Radio::new("appearance-chat-list-lines-2").label(tr(keys::Q_PREFS_2_LINES)),
                Radio::new("appearance-chat-list-lines-3").label(tr(keys::Q_PREFS_3_LINES)),
            ])
            .on_click(cx.listener(|this, &ix, _, cx| {
                this.set_appearance(cx, |a| {
                    a.preview_lines = if ix == 0 { 2 } else { 3 };
                });
            }));
        let mut body = div().flex().flex_col().gap_2().child(self.setting_spot(
            &["appearance.chat_list_rows"],
            self.appearance_section(
                cx,
                tr(keys::Q_PREFS_CHAT_LIST_ROWS),
                tr(keys::Q_PREFS_TWO_LINES_SHOWS_THE_TITLE),
                control.into_any_element(),
            ),
            cx,
        ));
        body = body.child(self.setting_spot(
            &["appearance.media_icons"],
            self.appearance_switch_row(
                cx,
                "appearance-chat-list-media-icons",
                tr(keys::Q_PREFS_MEDIA_ICONS),
                tr(keys::Q_PREFS_SHOW_A_PHOTO_VIDEO_OR),
                self.appearance.chat_list_media_icons,
                |a, on| a.chat_list_media_icons = on,
            ),
            cx,
        ));
        body = body.child(self.setting_spot(
            &["appearance.rich_preview"],
            self.appearance_switch_row(
                cx,
                "appearance-chat-list-rich-preview",
                tr(keys::Q_PREFS_FORMATTED_PREVIEW_TEXT),
                tr(keys::Q_PREFS_SHOW_BOLD_ITALIC_AND_OTHER),
                self.appearance.chat_list_rich_preview,
                |a, on| a.chat_list_rich_preview = on,
            ),
            cx,
        ));
        body = body.child(self.appearance_newsfeed_row(cx));
        body = body.child(self.appearance_swipe_action_section(cx));
        body.into_any_element()
    }

    /// Whether the Newsfeed tab shows above the chat list. Turning it off
    /// here needs no hint about where it comes back: this is where.
    fn appearance_newsfeed_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let title = tr(keys::Q_PREFS_SHOW_NEWSFEED);
        let control = Switch::new("appearance-show-newsfeed")
            .checked(self.chat_prefs.show_newsfeed)
            .accessibility_label(title)
            .on_click(cx.listener(|this, &on, _, cx| {
                this.set_chat_prefs(cx, |c| {
                    c.show_newsfeed = on;
                    c.newsfeed_hide_hint_shown |= !on;
                });
                if !on && this.newsfeed.is_open() {
                    this.close_newsfeed_view(cx);
                    this.open_folder_tab(None, cx);
                }
            }));
        let row = self.appearance_toggle_section(
            cx,
            title,
            tr(keys::Q_PREFS_SHOW_NEWSFEED_HINT),
            control.into_any_element(),
        );
        self.setting_spot(&["appearance.show_newsfeed"], row, cx)
    }

    /// Hide the Newsfeed tab (its menu's Hide). The first time, a toast
    /// says it comes back in Settings, with a link to the switch.
    pub(in crate::ui) fn hide_newsfeed(&mut self, cx: &mut Context<Self>) {
        let hint = !self.chat_prefs.newsfeed_hide_hint_shown;
        self.set_chat_prefs(cx, |c| {
            c.show_newsfeed = false;
            c.newsfeed_hide_hint_shown = true;
        });
        if self.newsfeed.is_open() {
            self.close_newsfeed_view(cx);
            self.open_folder_tab(None, cx);
        }
        if hint {
            self.set_note(
                StatusNote::info(tr(keys::Q_PREFS_NEWSFEED_HIDDEN_HINT)).with_click(
                    NoteClick::OpenSetting {
                        page: quill::settings_catalog::Page::Appearance,
                        target: "appearance.show_newsfeed",
                        action_label: tr(keys::SUGGEST_HIDE_NEW_TO_SETTINGS),
                    },
                ),
            );
        }
        cx.notify();
    }

    /// tdesktop's "Chat list quick action" (Settings > Chats): what a
    /// horizontal trackpad swipe on a chat row does. Disabled by default.
    pub(super) fn appearance_swipe_action_section(&self, cx: &mut Context<Self>) -> AnyElement {
        use quill::chat_swipe::SwipeAction;
        let current = self.appearance.swipe_action;
        let selected = SwipeAction::ALL.iter().position(|a| *a == current);
        let control = RadioGroup::vertical("appearance-swipe-action")
            .selected_index(selected)
            .children(SwipeAction::ALL.iter().map(|action| {
                Radio::new(("appearance-swipe-action", *action as usize))
                    .label(action.settings_label())
            }))
            .on_click(cx.listener(|this, &ix: &usize, _, cx| {
                if let Some(action) = SwipeAction::ALL.get(ix).copied() {
                    this.set_appearance(cx, |a| a.swipe_action = action);
                }
            }));
        self.setting_spot(
            &["appearance.chat_list_action"],
            self.appearance_section(
                cx,
                tr(keys::SETTINGS_QUICK_DIALOG_ACTION_TITLE),
                tr(keys::Q_PREFS_MIDDLE_CLICK_A_CHAT_OR),
                control.into_any_element(),
            ),
            cx,
        )
    }

    /// Send-key mode section (parity:settings-enter-send,
    /// parity:settings-ctrlenter-send): which keystroke sends a chat
    /// message. Lives in the Appearance dialog — Quill has no separate
    /// Chat Settings screen yet.
    /// `parity:platform-autostart` — "Launch at login" switch. OS-level
    /// (XDG Autostart on Linux, LaunchAgents on macOS); unsupported
    /// platforms render an explanatory line instead of the switch.
    pub(in crate::ui) fn general_autostart_section(&self, cx: &mut Context<Self>) -> AnyElement {
        if !quill::autostart::supported() {
            let note = self.appearance_section(
                cx,
                tr(keys::Q_PREFS_LAUNCH_AT_LOGIN),
                if quill::desktop_app_id::in_flatpak() {
                    tr(keys::Q_PREFS_AUTOSTART_FLATPAK)
                } else {
                    tr(keys::Q_PREFS_AUTOSTART_IS_NOT_AVAILABLE_ON)
                },
                div().into_any_element(),
            );
            return self.setting_spot(&["system.launch_at_login"], note, cx);
        }
        let on = quill::autostart::is_enabled();
        let control = Switch::new("general-autostart-switch")
            .checked(on)
            .accessibility_label(tr(keys::Q_PREFS_LAUNCH_QUILL_AT_LOGIN))
            .on_click(cx.listener(|this, &on, _, cx| {
                if let Err(err) = quill::autostart::set_enabled(on) {
                    this.set_note(StatusNote::error(err.to_string()));
                }
                cx.notify();
            }));
        let row = self.appearance_toggle_section(
            cx,
            tr(keys::Q_PREFS_LAUNCH_AT_LOGIN),
            tr(keys::Q_PREFS_START_QUILL_AUTOMATICALLY_WHEN_YOU),
            control.into_any_element(),
        );
        self.setting_spot(&["system.launch_at_login"], row, cx)
    }

    /// Re-read the handler 1, 3 and 8 s from now (so the status catches up
    /// with the system confirmation); a second call starts over.
    fn recheck_link_handler(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            for wait in [1u64, 2, 5] {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(wait))
                    .await;
                quill::link_handler::read_now();
                let Ok(()) = this.update(cx, |_, cx| cx.notify()) else {
                    return;
                };
            }
            let _ = this.update(cx, |this, cx| {
                this.preferences.link_handler_recheck = LinkHandlerRecheck::Idle;
                cx.notify();
            });
        });
        self.preferences.link_handler_recheck = LinkHandlerRecheck::Rechecking { _task: task };
    }

    /// The handler is read on a thread (Linux): draw again when it lands.
    fn repaint_when_link_handler_read(&mut self, cx: &mut Context<Self>) {
        let (landed, wait) = futures_channel::oneshot::channel::<()>();
        // One watcher at a time; none when no read runs.
        if !quill::link_handler::wake_when_read(move || {
            let _ = landed.send(());
        }) {
            return;
        }
        self.preferences.link_handler_watch = Some(cx.spawn(async move |this, cx| {
            // A read that died drops the sender: draw again then too.
            let _ = wait.await;
            let _ = this.update(cx, |this, cx| {
                this.preferences.link_handler_watch = None;
                cx.notify();
            });
        }));
    }

    /// "Open Telegram links with Quill": opt-in default handler for `tg:`
    /// links (`quill::link_handler`). Quill never claims it on its own.
    /// Windows/Linux get a switch; macOS cannot hand the scheme back to
    /// another app, so it gets a one-way "Make default" button.
    pub(in crate::ui) fn general_link_handler_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use quill::link_handler::{self, ControlKind, LinkHandlerState};
        let state = link_handler::state();
        self.repaint_when_link_handler_read(cx);
        let ours = state == Some(LinkHandlerState::Ours);
        // Nothing to turn on or off while the handler is unknown: it cannot be
        // managed, or the first read has not landed yet (drawn as checking).
        let unavailable = matches!(state, None | Some(LinkHandlerState::Unavailable(_)));
        let hint = if unavailable {
            link_handler::status_text(state.as_ref())
        } else {
            format!(
                "{} {}",
                link_handler::status_text(state.as_ref()),
                link_handler::turn_off_note()
            )
        };
        let control: AnyElement = match link_handler::control_kind() {
            ControlKind::Button if ours => div()
                .text_sm()
                .child(tr(keys::Q_PREFS_QUILL_IS_THE_DEFAULT))
                .into_any_element(),
            ControlKind::Button => Button::new("general-link-handler-button")
                .label(tr(keys::Q_PREFS_MAKE_QUILL_THE_DEFAULT))
                .disabled(unavailable)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Err(err) = link_handler::make_default() {
                        this.set_note(StatusNote::error(err));
                    }
                    // The system confirmation is asynchronous: re-read the
                    // handler a few times so the status catches up.
                    this.recheck_link_handler(cx);
                    cx.notify();
                }))
                .into_any_element(),
            ControlKind::Switch => Switch::new("general-link-handler-switch")
                .checked(ours)
                .disabled(unavailable)
                .accessibility_label(tr(keys::Q_PREFS_OPEN_TELEGRAM_LINKS_WITH_QUILL))
                .on_click(cx.listener(|this, &on, _, cx| {
                    let result = if on {
                        link_handler::make_default()
                    } else {
                        link_handler::release()
                    };
                    if let Err(err) = result {
                        this.set_note(StatusNote::error(err));
                    }
                    cx.notify();
                }))
                .into_any_element(),
        };
        let row = self.appearance_toggle_section(
            cx,
            tr(keys::Q_PREFS_OPEN_TELEGRAM_LINKS_WITH_QUILL),
            &hint,
            control,
        );
        self.setting_spot(&["system.open_links"], row, cx)
    }

    pub(in crate::ui) fn appearance_send_key_section(&self, cx: &mut Context<Self>) -> AnyElement {
        use quill::composer::SendKeyMode;
        let current = self.chat_prefs.send_key_mode;
        let control = RadioGroup::horizontal("appearance-send-key")
            .selected_index(Some(if current == SendKeyMode::Enter { 0 } else { 1 }))
            .children([
                Radio::new("appearance-send-key-enter").label(tr(keys::Q_PREFS_ENTER)),
                Radio::new("appearance-send-key-ctrlenter").label(if cfg!(target_os = "macos") {
                    tr(keys::Q_PREFS_CMD_ENTER)
                } else {
                    tr(keys::Q_PREFS_CTRL_ENTER)
                }),
            ])
            .on_click(cx.listener(|this, &ix, _, cx| {
                this.set_chat_prefs(cx, |c| {
                    c.send_key_mode = if ix == 0 {
                        SendKeyMode::Enter
                    } else {
                        SendKeyMode::CtrlEnter
                    };
                });
            }));
        self.appearance_section(
            cx,
            tr(keys::Q_PREFS_SEND_MESSAGES_WITH),
            tr(keys::Q_PREFS_ENTER_SENDS_OR_ENTER_INSERTS),
            control.into_any_element(),
        )
    }

    /// parity:platform-spellcheck: the spellcheck toggle (same row
    /// pattern as `appearance_switch_row`, but wired to ChatPrefs), plus
    /// tdesktop's spell-checker language list where Quill owns the
    /// dictionaries (Hunspell on Linux, ISpellChecker languages on
    /// Windows; macOS lets the system pick).
    pub(in crate::ui) fn appearance_spellcheck_section(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checked = self.chat_prefs.spellcheck_enabled;
        let hint = self.spell.info.hint();
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().child(tr(keys::Q_PREFS_CHECK_SPELLING)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(hint),
                    ),
            )
            .child(
                Switch::new("appearance-spellcheck")
                    .checked(checked)
                    .accessibility_label(tr(keys::Q_PREFS_CHECK_SPELLING))
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_chat_prefs(cx, |c| c.spellcheck_enabled = on);
                        this.sync_spellcheck_everywhere(cx);
                    })),
            );
        let languages_shown = checked && !self.spell.info.available.is_empty();
        let dictionaries_shown = checked && self.dictionary_manager_available();
        let row = self.setting_stand_in(
            !languages_shown,
            &["chats.spellcheck_languages"],
            row.into_any_element(),
            cx,
        );
        let row = self.setting_stand_in(!dictionaries_shown, &["chats.dictionaries"], row, cx);
        let mut control = div().flex().flex_col().gap_2().child(self.setting_spot(
            &["chats.spellcheck"],
            row,
            cx,
        ));
        if cfg!(target_os = "macos") {
            let row = self.system_text_replace_row(cx);
            control = control.child(self.setting_spot(&["chats.system_text_replace"], row, cx));
        }
        if languages_shown {
            let active = self.spell.info.active.clone();
            let mut chips = div().flex().flex_wrap().gap_2().child(self.appearance_chip(
                "spell-lang-auto",
                tr(keys::Q_PREFS_AUTOMATIC),
                self.spell.info.chosen.is_empty(),
                cx,
                |this, cx| this.set_spell_languages(Vec::new(), cx),
            ));
            for code in self.spell.info.available.clone() {
                let on = active.contains(&code);
                let base = active.clone();
                let toggled = code.clone();
                chips = chips.child(self.appearance_chip(
                    SharedString::from(format!("spell-lang-{code}")),
                    code.clone(),
                    on && !self.spell.info.chosen.is_empty(),
                    cx,
                    move |this, cx| {
                        let mut next = if this.spell.info.chosen.is_empty() {
                            base.clone()
                        } else {
                            this.spell.info.chosen.clone()
                        };
                        if let Some(i) = next.iter().position(|c| *c == toggled) {
                            next.remove(i);
                        } else {
                            next.push(toggled.clone());
                        }
                        this.set_spell_languages(next, cx);
                    },
                ));
            }
            control = control.child(self.setting_spot(&["chats.spellcheck_languages"], chips, cx));
        }
        if dictionaries_shown {
            let section = self.dictionary_manager_section(cx);
            control = control.child(self.setting_spot(&["chats.dictionaries"], section, cx));
        }
        self.appearance_section(
            cx,
            tr(keys::Q_PREFS_SPELLING),
            "",
            control.into_any_element(),
        )
    }

    /// tdesktop "System text replacements" (`systemTextReplace`, macOS
    /// only): the user's Keyboard → Text Replacements apply in the composer.
    fn system_text_replace_row(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .child(tr(keys::SETTINGS_SYSTEM_TEXT_REPLACE)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PREFS_USE_THE_SHORTCUTS_FROM_KEYBOARD)),
                    ),
            )
            .child(
                Switch::new("appearance-system-text-replace")
                    .checked(self.chat_prefs.system_text_replace)
                    .accessibility_label(tr(keys::SETTINGS_SYSTEM_TEXT_REPLACE))
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_chat_prefs(cx, |c| c.system_text_replace = on);
                    })),
            )
            .into_any_element()
    }

    /// tdesktop "Suggest emoji replacements" (`suggestEmoji`, default on):
    /// the `:name` emoji popup in the composer.
    pub(in crate::ui) fn appearance_suggest_emoji_section(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let suggest = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .child(tr(keys::Q_PREFS_SUGGEST_EMOJI_REPLACEMENTS)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PREFS_TYPE_AND_A_NAME_IN)),
                    ),
            )
            .child(
                Switch::new("appearance-suggest-emoji")
                    .checked(self.chat_prefs.suggest_emoji)
                    .accessibility_label(tr(keys::Q_PREFS_SUGGEST_EMOJI_REPLACEMENTS))
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_chat_prefs(cx, |c| c.suggest_emoji = on);
                        this.sync_suggest_menu(false, cx);
                    })),
            );
        // Quill's own: soft highlights on words that have an emoji
        // (`emoji_words`), part of the suggestions so it follows them.
        let highlight = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pl_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .child(tr(keys::Q_PREFS_HIGHLIGHT_EMOJI_WORDS)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PREFS_HIGHLIGHT_EMOJI_WORDS_ABOUT)),
                    ),
            )
            .child(
                Switch::new("appearance-highlight-emoji-words")
                    .checked(self.chat_prefs.suggest_emoji && self.chat_prefs.highlight_emoji_words)
                    .disabled(!self.chat_prefs.suggest_emoji)
                    .accessibility_label(tr(keys::Q_PREFS_HIGHLIGHT_EMOJI_WORDS))
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_chat_prefs(cx, |c| c.highlight_emoji_words = on);
                    })),
            );
        // tdesktop "Replace emoji automatically" (`replaceEmoji`).
        let replace = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .child(tr(keys::Q_PREFS_REPLACE_EMOJI_AUTOMATICALLY)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PREFS_TURN_AND_3_INTO_EMOJI)),
                    ),
            )
            .child(
                Switch::new("appearance-replace-emoji")
                    .checked(self.chat_prefs.replace_emoji)
                    .accessibility_label(tr(keys::Q_PREFS_REPLACE_EMOJI_AUTOMATICALLY))
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_chat_prefs(cx, |c| c.replace_emoji = on);
                    })),
            );
        let set_row = self.emoji_set_settings_row(cx);
        let control = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.setting_spot(&["chats.suggest_emoji"], suggest, cx))
            .child(highlight)
            .children(self.emoji_word_blocklist_row(cx))
            .child(self.setting_spot(&["chats.replace_emoji"], replace, cx))
            .child(self.setting_spot(&["chats.emoji_set"], set_row, cx))
            .into_any_element();
        // tdesktop Chat settings "Large emoji": one to three emoji alone in
        // a message show as big glyphs (the history renderer reads the same
        // `MediaPrefs::big_emoji`).
        let large = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().child(tr(keys::Q_PREFS_LARGE_EMOJI)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PREFS_SHOW_A_MESSAGE_OF_ONE)),
                    ),
            )
            .child(
                Switch::new("appearance-large-emoji")
                    .checked(
                        self.session()
                            .is_none_or(|s| s.settings.media_prefs.big_emoji),
                    )
                    .accessibility_label(tr(keys::Q_PREFS_LARGE_EMOJI))
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_media_pref(|prefs| prefs.big_emoji = on, cx)
                    })),
            );
        let large = self.setting_spot(&["chats.large_emoji"], large, cx);
        let control = div().flex().flex_col().gap_2().child(large).child(control);
        self.appearance_section(cx, tr(keys::Q_PREFS_EMOJI), "", control.into_any_element())
    }
}
