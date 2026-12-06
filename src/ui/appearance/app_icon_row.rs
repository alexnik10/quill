//! Appearance › App icon: a row of icon tiles, like Telegram for macOS's
//! alternative icons, plus a Custom tile for a picture the person chooses.
//! The selection is `AppearancePrefs::app_icon` (and `app_icon_custom` for
//! the picture); a click writes it through `set_appearance`, which shows
//! the new icon (`quill::app_icon::apply`).

use super::*;
use crate::ui::status_note::StatusNote;
use quill::app_icon::{AppIcon, Artwork, custom};
use std::path::PathBuf;

/// The icon's side in its tile.
const ICON_SIDE: Pixels = px(48.);

/// Corner radius of custom icon thumbnails, matching the shipped artwork silhouette.
const ICON_RADIUS: Pixels = px(11.);

/// The tiles, in order: the shipped icons, then Custom.
const TILES: [AppIcon; 6] = [
    AppIcon::Classic,
    AppIcon::Midnight,
    AppIcon::Sunset,
    AppIcon::Mint,
    AppIcon::Violet,
    AppIcon::Custom,
];

fn icon_name(icon: AppIcon) -> &'static str {
    tr(match icon {
        AppIcon::Classic => keys::Q_PREFS_APP_ICON_CLASSIC,
        AppIcon::Midnight => keys::Q_PREFS_APP_ICON_MIDNIGHT,
        AppIcon::Sunset => keys::Q_PREFS_APP_ICON_SUNSET,
        AppIcon::Mint => keys::Q_PREFS_APP_ICON_MINT,
        AppIcon::Violet => keys::Q_PREFS_APP_ICON_VIOLET,
        AppIcon::Custom => keys::Q_PREFS_APP_ICON_CUSTOM,
    })
}

/// Which icon a row of tiles chooses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum IconSlot {
    /// The app's icon: taskbar, Dock, window frame.
    App,
    /// The tray's full-color icon (Windows and Linux).
    Tray,
}

impl IconSlot {
    /// Whether a tile in `slot` should currently show as active. When
    /// monochrome tray mode is enabled on the Tray row, none of the color
    /// tray tiles is active on the tray right now.
    fn active_chosen(self, prefs: &AppearancePrefs) -> Option<AppIcon> {
        match self {
            IconSlot::App => Some(prefs.app_icon),
            IconSlot::Tray => (!prefs.tray_icon_monochrome).then_some(prefs.tray_icon),
        }
    }

    /// Choose `icon` here. Choosing any full-color tray icon (including
    /// Classic) turns "Use monochrome icon" off so the tray actually switches
    /// to it.
    fn choose(self, prefs: &mut AppearancePrefs, icon: AppIcon) {
        match self {
            IconSlot::App => prefs.app_icon = icon,
            IconSlot::Tray => {
                prefs.tray_icon = icon;
                prefs.tray_icon_monochrome = false;
            }
        }
    }

    fn group_id(self) -> &'static str {
        match self {
            IconSlot::App => "appearance-app-icon",
            IconSlot::Tray => "appearance-tray-icon",
        }
    }

    fn choose_id(self) -> &'static str {
        match self {
            IconSlot::App => "app-icon-choose",
            IconSlot::Tray => "tray-icon-choose",
        }
    }

    fn texts(self) -> (Key, Key, &'static [&'static str]) {
        match self {
            IconSlot::App => (
                keys::Q_PREFS_APP_ICON,
                keys::Q_PREFS_APP_ICON_ABOUT,
                &["appearance.app_icon"],
            ),
            IconSlot::Tray => (
                keys::Q_PREFS_TRAY_ICON,
                keys::Q_PREFS_TRAY_ICON_ABOUT,
                &["appearance.tray_icon"],
            ),
        }
    }
}

/// The test selector of an icon's tile in a row.
pub(in crate::ui) fn tile_selector(slot: IconSlot, icon: AppIcon) -> &'static str {
    match (slot, icon) {
        (IconSlot::App, AppIcon::Classic) => "app-icon-classic",
        (IconSlot::App, AppIcon::Midnight) => "app-icon-midnight",
        (IconSlot::App, AppIcon::Sunset) => "app-icon-sunset",
        (IconSlot::App, AppIcon::Mint) => "app-icon-mint",
        (IconSlot::App, AppIcon::Violet) => "app-icon-violet",
        (IconSlot::App, AppIcon::Custom) => "app-icon-custom",
        (IconSlot::Tray, AppIcon::Classic) => "tray-icon-classic",
        (IconSlot::Tray, AppIcon::Midnight) => "tray-icon-midnight",
        (IconSlot::Tray, AppIcon::Sunset) => "tray-icon-sunset",
        (IconSlot::Tray, AppIcon::Mint) => "tray-icon-mint",
        (IconSlot::Tray, AppIcon::Violet) => "tray-icon-violet",
        (IconSlot::Tray, AppIcon::Custom) => "tray-icon-custom",
    }
}

/// The folder of custom icon pictures.
pub(in crate::ui) fn custom_folder() -> PathBuf {
    custom::folder(&QuillApp::appearance_paths().root)
}

/// The custom picture's file, when one was chosen and still exists on disk.
fn custom_file(prefs: &AppearancePrefs) -> Option<PathBuf> {
    custom::path(&QuillApp::appearance_paths().root, &prefs.app_icon_custom)
        .filter(|path| path.is_file())
}

/// What the app icon shows for these prefs.
pub(in crate::ui) fn app_icon_artwork(prefs: &AppearancePrefs) -> Artwork {
    Artwork::of(prefs.app_icon, custom_file(prefs).as_deref())
}

/// What the tray's full-color icon shows for these prefs.
pub(in crate::ui) fn tray_icon_artwork(prefs: &AppearancePrefs) -> Artwork {
    Artwork::of(prefs.tray_icon, custom_file(prefs).as_deref())
}

/// Show the icons `prefs` choose: the app icon and the tray's.
pub(in crate::ui) fn apply_icons(prefs: &AppearancePrefs) {
    quill::app_icon::apply(app_icon_artwork(prefs));
    quill::app_icon::apply_tray(&tray_icon_artwork(prefs));
}

fn import_note(err: &custom::ImportError) -> &'static str {
    tr(match err {
        custom::ImportError::Read => keys::Q_PREFS_APP_ICON_CANT_READ,
        custom::ImportError::TooLarge => keys::Q_PREFS_APP_ICON_TOO_LARGE,
        custom::ImportError::NotAPicture => keys::Q_PREFS_APP_ICON_NOT_A_PICTURE,
        custom::ImportError::Write => keys::Q_PREFS_APP_ICON_CANT_SAVE,
    })
}

impl QuillApp {
    /// The App icon row.
    pub(in crate::ui) fn appearance_app_icon_section(&self, cx: &mut Context<Self>) -> AnyElement {
        self.icon_row(IconSlot::App, cx)
    }

    /// The Tray icon row; none on macOS, whose menu bar draws a one-color
    /// template icon.
    pub(in crate::ui) fn appearance_tray_icon_section(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        (!cfg!(target_os = "macos")).then(|| self.icon_row(IconSlot::Tray, cx))
    }

    /// Activate a tile (click or keyboard Enter/Space). If Custom is chosen
    /// without an existing picture on disk, opens the file picker instead.
    fn select_icon_tile(&mut self, slot: IconSlot, icon: AppIcon, cx: &mut Context<Self>) {
        if icon == AppIcon::Custom && custom_file(&self.appearance).is_none() {
            self.import_app_icon(slot, cx);
            return;
        }
        self.set_appearance(cx, |appearance| slot.choose(appearance, icon));
    }

    /// A row of icon tiles for `slot`: one centered selectable card per icon
    /// on a single row, the active choice ringed in the accent colour, and a
    /// button to choose the custom picture (one picture, shared by both rows).
    fn icon_row(&self, slot: IconSlot, cx: &mut Context<Self>) -> AnyElement {
        let chosen = slot.active_chosen(&self.appearance);
        let custom = custom_file(&self.appearance);
        let theme = cx.theme().clone();
        let tiles = TILES.map(|icon| {
            let name = icon_name(icon);
            let selected = chosen == Some(icon);
            let picture = match (icon.asset_path(), &custom) {
                (Some(asset), _) => img(asset).size(ICON_SIDE).into_any_element(),
                (None, Some(file)) => img(file.clone())
                    .size(ICON_SIDE)
                    .rounded(ICON_RADIUS)
                    .into_any_element(),
                // No picture yet: the tile asks for one.
                (None, None) => div()
                    .size(ICON_SIDE)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(ICON_RADIUS)
                    .border_1()
                    .border_dashed()
                    .border_color(theme.border)
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(IconName::Plus))
                    .into_any_element(),
            };
            let tile_id = tile_selector(slot, icon);
            let mut tile = div()
                .id(tile_id)
                .debug_selector(move || tile_id.into())
                .flex()
                .flex_1()
                .min_w_0()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1p5()
                .py_2()
                .px_1()
                .rounded(theme.radius_lg)
                .border_2()
                .cursor_pointer()
                .role(Role::RadioButton)
                .aria_selected(selected)
                .aria_label(name)
                .tab_index(0)
                .pressable(&theme);
            tile = if selected {
                tile.border_color(theme.primary)
                    .bg(theme.primary.opacity(0.10))
            } else {
                tile.border_color(theme.border.opacity(0.65))
            };
            let label = div()
                .text_xs()
                .whitespace_nowrap()
                .text_color(if selected {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .when(selected, |label| label.font_semibold())
                .when(!selected, |label| label.font_medium())
                .child(name);
            tile.child(picture)
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_icon_tile(slot, icon, cx);
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                    let mods = &event.keystroke.modifiers;
                    let unmodified = !mods.control && !mods.alt && !mods.platform && !mods.function;
                    if unmodified && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        this.select_icon_tile(slot, icon, cx);
                    }
                }))
                .into_any_element()
        });
        let picker = div()
            .id(slot.group_id())
            .w_full()
            .flex()
            .flex_row()
            .gap_2()
            .children(tiles);
        let choose = Button::new(slot.choose_id())
            .outline()
            .small()
            .label(tr(keys::Q_PREFS_APP_ICON_CHOOSE))
            .on_click(cx.listener(move |this, _, _, cx| this.import_app_icon(slot, cx)));
        let (title, about, spot) = slot.texts();
        let section = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().font_semibold().text_sm().child(tr(title)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(about)),
                    ),
            )
            .child(picker)
            .child(div().flex().child(choose));
        self.setting_spot(spot, section, cx)
    }

    /// "Choose a picture…": the picked file is squared, scaled and copied
    /// into the custom icon folder off the UI thread, then becomes `slot`'s
    /// icon. Earlier custom pictures are deleted once the new one is saved.
    /// Replacing an in-flight import task cancels the previous one.
    fn import_app_icon(&mut self, slot: IconSlot, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::Q_PREFS_APP_ICON_CHOOSE).into()),
        });
        // screen-scope: the app icon is an app-wide setting, not any account's.
        let task = cx.spawn(async move |this, cx| {
            let source = match picker.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(source) = source else {
                let _ = this.update(cx, |this, _| {
                    this.preferences.app_icon_import = None;
                });
                return;
            };
            let folder = custom_folder();
            let imported = cx
                .background_spawn({
                    let folder = folder.clone();
                    async move { custom::import(&folder, &source) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.preferences.app_icon_import = None;
                match imported {
                    Ok(name) => {
                        this.set_appearance(cx, |appearance| {
                            slot.choose(appearance, AppIcon::Custom);
                            appearance.app_icon_custom = name.clone();
                        });
                        cx.background_spawn(async move { custom::remove_others(&folder, &name) })
                            .detach();
                    }
                    Err(err) => {
                        this.set_note(StatusNote::error(import_note(&err).to_string()));
                        cx.notify();
                    }
                }
            });
        });
        self.preferences.app_icon_import = Some(task);
    }
}

/// Screenshot demos: a made-up picture (a warm disc on a dark tile)
/// imported as the custom icon and chosen.
#[cfg(feature = "demo-capture")]
pub(in crate::ui) fn demo_custom_icon(app: &mut QuillApp, cx: &mut Context<QuillApp>) {
    const SIDE: u32 = 256;
    let picture = image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let centre = SIDE as f32 / 2.;
        let distance = (x as f32 - centre).hypot(y as f32 - centre);
        if distance < SIDE as f32 * 0.3 {
            image::Rgba([255, 176, 46, 255])
        } else {
            image::Rgba([28, 32, 48, 255])
        }
    });
    let folder = custom_folder();
    let source = folder.join("demo-source.png");
    let _ = std::fs::create_dir_all(&folder);
    if picture
        .save_with_format(&source, image::ImageFormat::Png)
        .is_err()
    {
        return;
    }
    let imported = custom::import(&folder, &source);
    let _ = std::fs::remove_file(&source);
    if let Ok(name) = imported {
        app.set_appearance(cx, |a| {
            a.app_icon = AppIcon::Custom;
            a.app_icon_custom = name;
        });
    }
}

/// No-op twin for builds without `demo-capture`: the demo registry in
/// `register_demos!` compiles its closures unconditionally, so the name has
/// to exist even where the real demo does not.
#[cfg(not(feature = "demo-capture"))]
pub(in crate::ui) fn demo_custom_icon(_app: &mut QuillApp, _cx: &mut Context<QuillApp>) {}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "app_icon_tests.rs"]
mod tests;
