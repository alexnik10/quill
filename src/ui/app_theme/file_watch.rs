//! Live reload for custom `.tdesktop-theme` files on disk.
//!
//! While a custom theme is active (imported from an external path or stored /
//! symlinked in the themes folder), Quill watches its file and re-applies the
//! palette whenever the file is updated.
#![deny(clippy::indexing_slicing)]

use super::{CustomThemes, QuillApp};
use gpui_kit::*;
use quill::app_theme::{Palette, ThemeFile, ThemeId, store};
use quill::settings::ThemeChoice;
use std::path::{Path, PathBuf};

/// Stage of the active custom-theme file watcher. The task is owned by
/// `Watching`: leaving this stage drops it and closes the OS watch handle.
#[derive(Default)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) enum ThemeFileWatch {
    #[default]
    Idle,
    Watching {
        name: String,
        path: PathBuf,
        _task: Task<()>,
    },
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl ThemeFileWatch {
    fn is_watching(&self, name: &str, path: &Path) -> bool {
        matches!(
            self,
            Self::Watching {
                name: current_name,
                path: current_path,
                ..
            } if current_name == name && current_path == path
        )
    }

    fn stop(&mut self) {
        *self = Self::Idle;
    }

    /// Back to `Idle` if `(name, path)` is the watch in place; `false` when
    /// a newer watch (or none) has taken over.
    fn end(&mut self, name: &str, path: &Path) -> bool {
        let current = self.is_watching(name, path);
        if current {
            self.stop();
        }
        current
    }

    fn start(&mut self, name: String, path: PathBuf, task: Task<()>) {
        *self = Self::Watching {
            name,
            path,
            _task: task,
        };
    }
}

/// Read `name` from its external `source` path when present and readable,
/// falling back to the stored copy in `dir`.
pub(super) fn load_theme_file(
    dir: &Path,
    name: &str,
    source: Option<&Path>,
) -> Result<ThemeFile, store::StoreError> {
    if let Some(path) = source
        && let Ok(file) = store::read(path)
    {
        return Ok(file);
    }
    store::load(dir, name)
}

/// Read and parse a watched theme file into a palette. Empty or half-written
/// files with no known keys return `None` so the active theme stays put.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn read_watched_palette(path: &Path) -> Option<Palette> {
    let file = store::read(path).ok()?;
    file.sets_known_keys().then(|| super::file_palette(&file))
}

impl QuillApp {
    /// External source file recorded when `name` was imported, if any.
    pub(super) fn custom_theme_source(&self, name: &str) -> Option<PathBuf> {
        self.appearance
            .custom_theme_sources
            .get(name)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
    }

    /// File path to watch for live updates to custom theme `name`.
    pub(super) fn custom_theme_watch_path(&self, name: &str) -> PathBuf {
        self.custom_theme_source(name)
            .unwrap_or_else(|| store::theme_path(&Self::themes_dir(), name))
    }

    /// Read custom theme `name`, preferring its recorded external source path.
    pub(super) fn load_custom_theme_file(
        &self,
        name: &str,
    ) -> Result<ThemeFile, store::StoreError> {
        load_theme_file(
            &Self::themes_dir(),
            name,
            self.custom_theme_source(name).as_deref(),
        )
    }

    /// Apply a freshly reloaded palette for custom theme `name`.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) fn apply_reloaded_custom_theme(
        &mut self,
        name: &str,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        let themes = &mut self.preferences.app_theme;
        // A read of the old file still in flight would put the old palette back.
        if themes
            .palette_read
            .as_ref()
            .is_some_and(|(reading, _)| reading == name)
        {
            themes.palette_read = None;
        }
        themes.cache_palette(name.to_string(), Some(palette));
        themes.custom = CustomThemes::Unread;
        self.apply_appearance(cx);
    }

    /// Keep the custom-theme file watcher in step with the active theme: watch
    /// while a custom theme is active (outside screenshot demos, high contrast,
    /// the palette editor and Omarchy), and stop as soon as anything else is.
    pub(crate) fn sync_custom_theme_watch(&mut self, cx: &mut Context<Self>) {
        if self.demo_session.is_some() {
            return;
        }
        let target = self.active_custom_theme_target(cx);
        let Some((name, path)) = target else {
            self.preferences.app_theme.file_watch.stop();
            return;
        };
        if self
            .preferences
            .app_theme
            .file_watch
            .is_watching(&name, &path)
        {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            self.start_linux_theme_watch(name, path, cx);
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (name, path);
            self.preferences.app_theme.file_watch.stop();
        }
    }

    fn active_custom_theme_target(&self, cx: &App) -> Option<(String, PathBuf)> {
        if self.appearance.theme == ThemeChoice::HighContrast
            || self.preferences.app_theme.editor.is_some()
            || (self.appearance.follow_omarchy && self.omarchy_theme().is_some())
        {
            return None;
        }
        let night = self.night_mode_now(cx);
        match self.appearance.theme_for(night) {
            ThemeId::Custom(name) => Some((name.clone(), self.custom_theme_watch_path(name))),
            ThemeId::Builtin(_) | ThemeId::Omarchy => None,
        }
    }

    /// The watch task for `(name, path)` has ended. Back to `Idle` when it
    /// is still the watch in place; a watch whose directory went away is
    /// placed again at once (a directory recreated at the same path is
    /// watched again, a missing one leaves it `Idle` until the next pass).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) fn end_custom_theme_watch(
        &mut self,
        name: &str,
        path: &Path,
        end: WatchEnd,
        cx: &mut Context<Self>,
    ) {
        if self.preferences.app_theme.file_watch.end(name, path) && end == WatchEnd::Invalidated {
            self.sync_custom_theme_watch(cx);
        }
    }

    #[cfg(target_os = "linux")]
    fn start_linux_theme_watch(&mut self, name: String, path: PathBuf, cx: &mut Context<Self>) {
        let watch_name = name.clone();
        let watch_path = path.clone();
        // screen-scope: the theme file watcher re-applies the app's appearance for whichever account is on screen.
        let task = cx.spawn(async move |this, cx| {
            let end = watch_theme_file(&this, &watch_name, &watch_path, cx).await;
            let _ = this.update(cx, |app, cx| {
                app.end_custom_theme_watch(&watch_name, &watch_path, end, cx);
            });
        });
        self.preferences
            .app_theme
            .file_watch
            .start(name, path, task);
    }
}

/// How a watch task ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) enum WatchEnd {
    /// The watch could not be placed or read; the next pass tries again.
    Failed,
    /// The watched directory was deleted or moved away.
    Invalidated,
    /// Quill went away.
    Closed,
}

/// Read `path` off the UI thread and apply it to `name` while that is still
/// the watch in place.
#[cfg(target_os = "linux")]
async fn reload_watched(
    this: &WeakEntity<QuillApp>,
    name: &str,
    path: &Path,
    cx: &mut AsyncApp,
) -> Result<(), WatchEnd> {
    let read_path = path.to_path_buf();
    let Some(palette) = cx
        .background_executor()
        .spawn(async move { read_watched_palette(&read_path) })
        .await
    else {
        return Ok(());
    };
    this.update(cx, |app, cx| {
        if app.preferences.app_theme.file_watch.is_watching(name, path) {
            app.apply_reloaded_custom_theme(name, palette, cx);
        }
    })
    .map_err(|_| WatchEnd::Closed)
}

/// Watch `path` until the watch fails, its directory goes away or Quill
/// closes, re-applying `name` on every change.
#[cfg(target_os = "linux")]
async fn watch_theme_file(
    this: &WeakEntity<QuillApp>,
    name: &str,
    path: &Path,
    cx: &mut AsyncApp,
) -> WatchEnd {
    use quill::app_theme::watch::{FileWatcher, WatchEvent};
    use std::os::fd::AsFd;
    // Placing the watch resolves symlinks: off the UI thread.
    let open_path = path.to_path_buf();
    let Ok(watcher) = cx
        .background_executor()
        .spawn(async move { FileWatcher::new(&open_path) })
        .await
    else {
        return WatchEnd::Failed;
    };
    let (fd, mut targets) = watcher.into_parts();
    let Ok(async_fd) = async_io::Async::new(fd) else {
        return WatchEnd::Failed;
    };
    // The file may have changed while unwatched (for example while another theme was active).
    if let Err(end) = reload_watched(this, name, path, cx).await {
        return end;
    }
    loop {
        if async_fd.readable().await.is_err() {
            return WatchEnd::Failed;
        }
        match targets.drain(async_fd.get_ref().as_fd(), path) {
            Ok(WatchEvent::Unchanged) => {}
            Ok(WatchEvent::Changed) => {
                if let Err(end) = reload_watched(this, name, path, cx).await {
                    return end;
                }
            }
            Ok(WatchEvent::Invalidated) => return WatchEnd::Invalidated,
            Err(_) => return WatchEnd::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ThemeFileWatch, load_theme_file, read_watched_palette};
    use gpui_kit::Task;
    use quill::app_theme::{BuiltinTheme, PaletteKey, ThemeFile, store};
    use std::path::{Path, PathBuf};

    #[test]
    fn watch_stage_tracks_target_and_stops_cleanly() {
        let mut watch = ThemeFileWatch::default();
        let path = PathBuf::from("/tmp/wal.tdesktop-theme");
        assert!(!watch.is_watching("wal", &path));
        watch.start("wal".into(), path.clone(), Task::ready(()));
        assert!(watch.is_watching("wal", &path));
        assert!(!watch.is_watching("other", &path));
        assert!(!watch.is_watching("wal", Path::new("/tmp/other.tdesktop-theme")));
        watch.stop();
        assert!(matches!(watch, ThemeFileWatch::Idle));
    }

    #[test]
    fn ending_a_watch_only_stops_the_watch_in_place() {
        let mut watch = ThemeFileWatch::default();
        let path = PathBuf::from("/tmp/wal.tdesktop-theme");
        watch.start("wal".into(), path.clone(), Task::ready(()));
        // A stale task for another theme or file leaves the current watch alone.
        assert!(!watch.end("other", &path));
        assert!(!watch.end("wal", Path::new("/tmp/old.tdesktop-theme")));
        assert!(watch.is_watching("wal", &path));
        // The current watch's own end (for example its directory was deleted) goes back to Idle.
        assert!(watch.end("wal", &path));
        assert!(matches!(watch, ThemeFileWatch::Idle));
        assert!(!watch.end("wal", &path));
    }

    #[test]
    fn load_theme_file_prefers_source_and_falls_back_to_store() {
        let root = quill::scratch::process_dir("quill-theme-source-fallback");
        let _ = std::fs::remove_dir_all(&root);
        let store_dir = root.join("themes");
        let source_path = root.join("wal.tdesktop-theme");

        let mut stored = ThemeFile::from_palette(&BuiltinTheme::Night.palette());
        stored.set_color(PaletteKey::WindowBg, 0x1111_11ff);
        store::save(&store_dir, "wal", &stored).expect("save stored");

        let mut external = ThemeFile::from_palette(&BuiltinTheme::Night.palette());
        external.set_color(PaletteKey::WindowBg, 0x2222_22ff);
        std::fs::write(&source_path, external.to_zip()).expect("write source");

        let from_source = load_theme_file(&store_dir, "wal", Some(&source_path)).expect("source");
        assert_eq!(from_source.raw("windowBg"), Some("#222222"));

        std::fs::remove_file(&source_path).expect("remove source");
        let fallback = load_theme_file(&store_dir, "wal", Some(&source_path)).expect("fallback");
        assert_eq!(fallback.raw("windowBg"), Some("#111111"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn watched_read_ignores_empty_files_and_parses_valid_themes() {
        let root = quill::scratch::process_dir("quill-theme-watched-read");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("dir");
        let path = root.join("wal.tdesktop-theme");

        std::fs::write(&path, b"").expect("empty");
        assert!(read_watched_palette(&path).is_none());

        let mut theme = ThemeFile::from_palette(&BuiltinTheme::Night.palette());
        theme.set_color(PaletteKey::WindowBg, 0x1234_56ff);
        std::fs::write(&path, theme.to_zip()).expect("zip");
        let palette = read_watched_palette(&path).expect("palette");
        assert_eq!(palette.rgb(PaletteKey::WindowBg), 0x123456);

        let _ = std::fs::remove_dir_all(&root);
    }
}
