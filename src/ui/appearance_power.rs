//! Appearance: interface font family, system accent refresh and the
//! "Battery and animations" switches (tdesktop `settings_power_saving.cpp`,
//! `chat/font` in `settings_chat.cpp`).
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use super::open_sans;
use super::settings_state::SystemAccent;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::theme::{ActiveTheme, Theme, installed_font_names};
use gpui_kit::*;
use quill::lang::{Key, keys, tr};
use quill::power_saving::{Flag, GROUPS, with_flag};
use quill::settings::MediaPrefs;
use std::sync::OnceLock;

/// The first entry of the font list: the platform default (`lng_font_default`).
const DEFAULT_LABEL: &str = "Default";

/// One row of the font family list, drawn in its own typeface the way
/// tdesktop's `ChooseFontBox` previews each family. `None` is the platform
/// default.
#[derive(Debug, Clone)]
pub(in crate::ui) struct FontChoice {
    family: Option<SharedString>,
}

/// Settings → Appearance: the searchable font family list.
pub(in crate::ui) type FontPicker = Entity<SelectState<SearchableVec<FontChoice>>>;

impl SelectItem for FontChoice {
    type Value = Option<SharedString>;

    fn title(&self) -> SharedString {
        self.family
            .clone()
            .unwrap_or_else(|| SharedString::from(DEFAULT_LABEL))
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let face = match &self.family {
            Some(family) => {
                open_sans::have(family, cx);
                family.clone()
            }
            None => SharedString::from(interface_font("", "", cx)),
        };
        div()
            .min_w_0()
            .truncate()
            .font_family(face)
            .child(self.title())
    }

    fn value(&self) -> &Option<SharedString> {
        &self.family
    }
}

/// Installed font families and the one Quill brings; the kit lists them once
/// per run.
fn installed_fonts(cx: &App) -> &'static [String] {
    static FONTS: OnceLock<Vec<String>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let shipped = open_sans::SHIPPED.then(|| open_sans::NAME.to_string());
        let installed = installed_font_names(cx).iter().cloned();
        quill::font_choice::choices(installed.chain(shipped))
    })
}

/// The family to draw the interface in: the stored choice, else the style's
/// font, whichever is there first, else the platform default the theme started
/// with.
pub(super) fn interface_font(stored: &str, style: &str, cx: &mut App) -> String {
    static DEFAULT: OnceLock<String> = OnceLock::new();
    let default = DEFAULT.get_or_init(|| cx.global::<Theme>().font_family.to_string());
    let named = [stored, style]
        .into_iter()
        .filter(|name| !name.trim().is_empty())
        .find_map(|name| quill::font_choice::resolve(name, installed_fonts(cx)));
    let Some(family) = named else {
        return default.clone();
    };
    open_sans::have(family, cx);
    family.to_string()
}

/// Whether text can be drawn in the font a style names.
pub(super) fn has_font(name: &str, cx: &App) -> bool {
    quill::font_choice::resolve(name, installed_fonts(cx)).is_some()
}

/// The switch id for a power-saving flag.
fn flag_id(flag: Flag) -> &'static str {
    match flag {
        Flag::Animations => "power-animations",
        Flag::StickersPanel => "power-stickers-panel",
        Flag::StickersChat => "power-stickers-chat",
        Flag::EmojiPanel => "power-emoji-panel",
        Flag::EmojiReactions => "power-emoji-reactions",
        Flag::EmojiChat => "power-emoji-chat",
        Flag::ChatBackground => "power-chat-background",
        Flag::ChatSpoiler => "power-spoiler",
        Flag::Calls => "power-calls",
        Flag::EmojiStatus => "power-emoji-status",
        Flag::ChatEffects => "power-chat-effects",
    }
}

/// The catalog entry a power-saving switch is.
fn flag_setting(flag: Flag) -> &'static [&'static str] {
    match flag {
        Flag::Animations => &["power.interface"],
        Flag::StickersPanel => &["power.stickers_panel"],
        Flag::StickersChat => &["power.stickers_chat"],
        Flag::EmojiPanel => &["power.emoji_panel"],
        Flag::EmojiReactions => &["power.emoji_reactions"],
        Flag::EmojiChat => &["power.emoji_chat"],
        Flag::ChatBackground => &["power.wallpaper_rotation"],
        Flag::ChatSpoiler => &["power.spoiler_effect"],
        Flag::Calls => &["power.calls"],
        Flag::EmojiStatus => &["power.emoji_status"],
        Flag::ChatEffects => &["power.message_effects"],
    }
}

impl QuillApp {
    /// Refresh the operating system's accent color. macOS and Windows read
    /// it right away. On Linux the read runs on a background thread (it
    /// spawns `gdbus`), so this only requests it and returns the cached
    /// value; a task waiting on the read's receiver applies the result once it
    /// lands (a read that starts while one is awaited takes the wait over).
    pub(in crate::ui) fn refresh_system_accent(&mut self, cx: &mut Context<Self>) {
        // Screenshot demos keep their fixture accent.
        if self.demo_session.is_some() {
            return;
        }
        let (landed, landing) = futures_channel::oneshot::channel::<()>();
        let started = quill::system_accent::refresh_then(move || {
            let _ = landed.send(());
        });
        let color = quill::system_accent::read();
        if !started && !quill::system_accent::pending() {
            let waited = matches!(self.preferences.system_accent, SystemAccent::Reading { .. });
            self.preferences.system_accent = SystemAccent::Read(color);
            // The wait that was cancelled would have applied it.
            if waited {
                self.apply_appearance(cx);
            }
            return;
        }
        // Another refresh's wait still covers a read that is running; a
        // read this call started has its own receiver, so it takes over.
        if !started
            && let SystemAccent::Reading { color: known, .. } = &mut self.preferences.system_accent
        {
            *known = color;
            return;
        }
        // screen-scope: the system accent is an app-wide setting; it applies to whichever account is on screen.
        let wait = cx.spawn(async move |this, cx| {
            // Ends when the read thread says so, or drops its end.
            let _ = landing.await;
            let _ = this.update(cx, |this, cx| {
                this.preferences.system_accent = SystemAccent::Read(quill::system_accent::read());
                this.apply_appearance(cx);
                cx.notify();
            });
        });
        self.preferences.system_accent = SystemAccent::Reading { color, _wait: wait };
    }

    /// The font family picker state: "Default" first, then the installed
    /// families, searchable.
    pub(super) fn new_font_picker(
        stored: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FontPicker {
        let installed = installed_fonts(cx);
        let mut items = vec![FontChoice { family: None }];
        items.extend(installed.iter().map(|name| FontChoice {
            family: Some(SharedString::from(name.clone())),
        }));
        let selected = quill::font_choice::resolve(stored, installed)
            .and_then(|name| installed.iter().position(|n| n == name))
            .map_or(0, |ix| ix + 1);
        let picker = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(items),
                Some(IndexPath::new(selected)),
                window,
                cx,
            )
            .searchable(true)
        });
        cx.subscribe(
            &picker,
            |this, _, event: &SelectEvent<SearchableVec<FontChoice>>, cx| {
                let SelectEvent::Confirm(value) = event;
                let family = value
                    .clone()
                    .flatten()
                    .map_or_else(String::new, |name| name.to_string());
                this.set_appearance(cx, |a| a.font_family = family);
            },
        )
        .detach();
        picker
    }

    /// tdesktop's "Font family" row.
    pub(in crate::ui) fn appearance_font_family_section(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let missing = !self.appearance.font_family.is_empty()
            && quill::font_choice::resolve(&self.appearance.font_family, installed_fonts(cx))
                .is_none();
        let hint = if missing {
            tr(keys::Q_MISC_THIS_FONT_ISNT_INSTALLED_SO).to_string()
        } else {
            tr(keys::Q_MISC_THE_FONT_FOR_THE_WHOLE).to_string()
        };
        self.setting_spot(
            &["appearance.font_family"],
            self.appearance_section(
                cx,
                tr(keys::Q_MISC_FONT_FAMILY),
                &hint,
                Select::new(&self.preferences.font_picker)
                    .search_placeholder(tr(keys::Q_MISC_SEARCH_FONTS))
                    .accessibility_label(tr(keys::Q_MISC_INTERFACE_FONT_FAMILY))
                    .menu_max_h(px(280.))
                    .w(px(260.))
                    .into_any_element(),
            ),
            cx,
        )
    }

    /// "Battery and animations": one switch per category, checked while the
    /// animation plays (tdesktop's checkboxes are the inverse of its flags),
    /// then "Save Power on Low Battery" where the platform reports a
    /// battery saver. While that saver forces everything on, the switches
    /// are dimmed and a click explains why they do not change.
    pub(in crate::ui) fn appearance_power_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let bits = self.appearance.power_saving;
        let muted = cx.theme().muted_foreground;
        let saver = quill::battery_saving::state();
        let forced = quill::battery_saving::forcing_for(
            saver,
            quill::battery_saving::thermal_hot(),
            self.appearance.battery_saver.ignores(),
        );
        let mut groups = div().flex().flex_col().gap_2();
        for group in &GROUPS {
            let mut block = div().flex().flex_col().gap_1();
            if let Some(title) = group.title {
                block = block.child(div().text_xs().text_color(muted).child(tr(title)));
            }
            for &(flag, label) in group.items {
                let playing = bits & flag.bit() == 0;
                let row = self.appearance_switch_row(
                    cx,
                    flag_id(flag),
                    tr(label),
                    "",
                    playing,
                    move |prefs, on| prefs.power_saving = with_flag(prefs.power_saving, flag, !on),
                );
                block = block.child(self.setting_spot(flag_setting(flag), row, cx));
            }
            groups = groups.child(block);
        }
        if forced {
            // tdesktop dims the box and a click shows the toast.
            groups = groups.relative().opacity(0.6).child(
                // click-through-ok: covers the dimmed rows, which a click
                // explains instead of toggling.
                div()
                    .id("power-forced-overlay")
                    .absolute()
                    .inset_0()
                    .cursor_pointer()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_status_note(StatusNote::silent(forced_message()), cx);
                    })),
            );
        }
        // The page heading already says "Battery and Animations"; the card
        // opens with tdesktop's subtitle instead of repeating it.
        let subtitle = div()
            .text_xs()
            .text_color(muted)
            .child(tr(keys::SETTINGS_POWER_SUBTITLE))
            .into_any_element();
        let subtitle = self.setting_stand_in(saver.is_none(), &["power.save_power"], subtitle, cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(subtitle)
            .child(groups)
            .child(self.autoplay_clips_group(cx));
        if saver.is_some() {
            body = body
                .child(div().mt_2().child(self.setting_spot(
                    &["power.save_power"],
                    self.appearance_switch_row(
                        cx,
                        "power-auto",
                        tr(keys::SETTINGS_POWER_AUTO),
                        "",
                        !self.appearance.battery_saver.ignores(),
                        |prefs, on| prefs.battery_saver = quill::settings::BatterySaver::from(!on),
                    ),
                    cx,
                )))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::SETTINGS_POWER_AUTO_ABOUT)),
                );
        }
        body.into_any_element()
    }
}

impl QuillApp {
    /// Autoplay for videos, GIFs and round video messages, beside the
    /// sticker and emoji ones. These are the account's media preferences
    /// (not power flags), and a battery saver does not dim them. Whether
    /// a clip plays never depends on "Download media automatically".
    fn autoplay_clips_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = self
            .session()
            .map(|session| session.settings.media_prefs.clone())
            .unwrap_or_default();
        let muted = cx.theme().muted_foreground;
        let rows: [(
            &'static [&'static str],
            &'static str,
            Key,
            bool,
            fn(&mut MediaPrefs, bool),
        ); 3] = [
            (
                &["power.autoplay_videos"],
                "media-pref-autoplay-videos",
                keys::Q_PREFS_AUTOPLAY_VIDEOS,
                prefs.autoplay_videos,
                |prefs, on| prefs.autoplay_videos = on,
            ),
            (
                &["power.autoplay_gifs"],
                "media-pref-autoplay-gifs",
                keys::Q_PREFS_AUTOPLAY_GIFS,
                prefs.autoplay_gifs,
                |prefs, on| prefs.autoplay_gifs = on,
            ),
            (
                &["power.autoplay_video_messages"],
                "media-pref-autoplay-video-messages",
                keys::Q_PREFS_AUTOPLAY_VIDEO_MESSAGES,
                prefs.autoplay_video_messages(),
                |prefs, on| prefs.autoplay_video_messages = Some(on),
            ),
        ];
        let mut block = div().mt_2().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .text_color(muted)
                .child(tr(keys::Q_SETTINGS_POWER_SEC_CLIPS)),
        );
        for (spot, id, label, checked, update) in rows {
            let row = self.media_switch_row(cx, id, label, checked, update);
            block = block.child(self.setting_spot(spot, row, cx));
        }
        block.into_any_element()
    }

    fn media_switch_row(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        label: Key,
        checked: bool,
        update: fn(&mut MediaPrefs, bool),
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().min_w_0().text_sm().child(tr(label)))
            .child(
                Switch::new(id)
                    .checked(checked)
                    .accessibility_label(tr(label))
                    .on_click(cx.listener(move |this, &on, _, cx| {
                        this.set_media_pref(|prefs| update(prefs, on), cx);
                        if !on {
                            // A clip that was playing stops with its switch.
                            this.stop_autoplaying_clips(cx);
                        }
                    })),
            )
            .into_any_element()
    }

    /// Switching autoplay off ends what already plays by itself; a clip
    /// the user started stays until they stop it.
    fn stop_autoplaying_clips(&mut self, cx: &mut Context<Self>) {
        self.stop_animation_playback();
        self.players.inline_videos.clear();
        cx.notify();
    }
}

/// tdesktop `lng_settings_power_turn_off`.
fn forced_message() -> &'static str {
    tr(keys::SETTINGS_POWER_TURN_OFF)
}
