//! Custom themes read off the UI thread: a theme's background image is
//! decoded for the colour standing for it (`image_color`), which takes tens
//! of milliseconds for a large picture.
#![deny(clippy::indexing_slicing)]

use super::{CustomTheme, CustomThemes, QuillApp, file_palette, file_watch};
use gpui_kit::*;
use quill::app_theme::{Palette, ThemeId, store};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every readable custom theme in `dir`, for the chooser's tiles.
fn read_custom_themes(dir: &Path, sources: &BTreeMap<String, String>) -> Vec<CustomTheme> {
    store::list(dir)
        .into_iter()
        .filter_map(|name| {
            let source = sources.get(&name).filter(|p| !p.is_empty()).map(Path::new);
            let file = file_watch::load_theme_file(dir, &name, source).ok()?;
            Some(CustomTheme::of(name, &file_palette(&file)))
        })
        .collect()
}

fn read_custom_palette(dir: &Path, name: &str, source: Option<&Path>) -> Option<Palette> {
    file_watch::load_theme_file(dir, name, source)
        .ok()
        .map(|file| file_palette(&file))
}

/// A custom theme's palette as [`QuillApp::custom_theme_palette`] has it.
pub(super) enum PaletteRead {
    /// Read: `None` when the file could not be.
    Read(Option<Palette>),
    /// Being read: what to show meanwhile.
    Reading((ThemeId, Palette)),
}

impl QuillApp {
    /// The custom themes for the chooser, read off the UI thread the first
    /// time; empty until then. A file that cannot be read is left out.
    pub(crate) fn custom_themes(&mut self, cx: &mut Context<Self>) -> &[CustomTheme] {
        let themes = &mut self.preferences.app_theme;
        if matches!(themes.custom, CustomThemes::Unread) {
            let dir = Self::themes_dir();
            let sources = self.appearance.custom_theme_sources.clone();
            let read = cx.background_spawn(async move { read_custom_themes(&dir, &sources) });
            themes.custom = CustomThemes::Reading {
                _task: cx.spawn(async move |this, cx| {
                    let read = read.await;
                    let _ = this.update(cx, |this, cx| {
                        this.preferences.app_theme.custom = CustomThemes::Read(read);
                        cx.notify();
                    });
                }),
            };
        }
        match &self.preferences.app_theme.custom {
            CustomThemes::Read(themes) => themes,
            CustomThemes::Unread | CustomThemes::Reading { .. } => &[],
        }
    }

    /// A custom theme's palette, read once per theme. While a theme is read
    /// off the UI thread the theme applied before stays, and the appearance
    /// is applied again once it is in. With nothing applied yet (at
    /// startup) it is read at once, as tdesktop applies its theme before
    /// the first frame.
    pub(super) fn custom_theme_palette(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> PaletteRead {
        let source: Option<PathBuf> = self.custom_theme_source(name);
        let themes = &mut self.preferences.app_theme;
        if let Some(palette) = themes.cached_palette(name) {
            return PaletteRead::Read(palette);
        }
        let Some(shown) = themes.applied.clone() else {
            // A failed read is not kept: the next pass reads it again.
            let palette = read_custom_palette(&Self::themes_dir(), name, source.as_deref());
            if palette.is_some() {
                themes.cache_palette(name.to_string(), palette.clone());
            }
            return PaletteRead::Read(palette);
        };
        if !themes
            .palette_read
            .as_ref()
            .is_some_and(|(reading, _)| reading == name)
        {
            let dir = Self::themes_dir();
            let wanted = name.to_string();
            let read = cx.background_spawn(async move {
                read_custom_palette(&dir, &wanted, source.as_deref())
            });
            let wanted = name.to_string();
            // screen-scope: the palette read is an app-wide setting; it applies to whichever account is on screen.
            let task = cx.spawn(async move |this, cx| {
                let palette = read.await;
                let _ = this.update(cx, |this, cx| {
                    let themes = &mut this.preferences.app_theme;
                    themes.palette_read = None;
                    themes.cache_palette(wanted.clone(), palette);
                    this.apply_appearance(cx);
                    // A failed read stood for this pass only.
                    this.preferences.app_theme.forget_failed(&wanted);
                });
            });
            themes.palette_read = Some((name.to_string(), task));
        }
        PaletteRead::Reading(shown)
    }
}
