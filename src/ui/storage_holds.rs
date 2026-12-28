//! The cache files that are open, which the automatic storage cleanup
//! leaves alone (`quill::storage_cleanup`): what video players and the audio
//! player read, what a viewer shows and what the composer is about to send.
//! A video player says so itself, with a [`FileHold`] it keeps while it has
//! the file open. A file handed to the system, to open, preview or show, is
//! held until Quill quits ([`hold_until_quit`]).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use quill::ids::FileId;
use quill::telegram::envelope::StoryContentView;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

thread_local! {
    /// Players live on the UI thread.
    static HELD: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static HANDED_OUT: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
}

/// `path` was handed to another app, which may read or edit it for as long as
/// it likes without Quill hearing of it.
pub(crate) fn hold_until_quit(path: &Path) {
    HANDED_OUT.with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.insert(path.to_path_buf());
        }
    });
}

/// `path` is open for as long as this lives.
pub(crate) struct FileHold(PathBuf);

impl FileHold {
    pub(crate) fn new(path: &Path) -> Self {
        HELD.with(|held| {
            if let Ok(mut held) = held.try_borrow_mut() {
                held.push(path.to_path_buf());
            }
        });
        Self(path.to_path_buf())
    }
}

impl Drop for FileHold {
    fn drop(&mut self) {
        // A thread that is ending has no list left to clean.
        let _ = HELD.try_with(|held| {
            if let Ok(mut held) = held.try_borrow_mut()
                && let Some(index) = held.iter().position(|path| *path == self.0)
            {
                held.swap_remove(index);
            }
        });
    }
}

fn player_files() -> Vec<PathBuf> {
    HELD.with(|held| {
        held.try_borrow()
            .map(|held| held.clone())
            .unwrap_or_default()
    })
}

impl QuillApp {
    pub(super) fn files_in_use(&self) -> Vec<PathBuf> {
        let mut paths = player_files();
        HANDED_OUT.with(|held| {
            if let Ok(held) = held.try_borrow() {
                paths.extend(held.iter().cloned());
            }
        });
        paths.extend(self.players.audio.held_path().map(Path::to_path_buf));
        paths.extend(
            self.composer_sends
                .attachments()
                .map(|attachment| attachment.path.clone()),
        );
        let mut shown: Vec<FileId> = Vec::new();
        for item in self.viewer_items_in_every_window() {
            shown.extend(item.display_file_ids.iter().copied());
            shown.push(item.download_file_id);
            shown.extend(item.play_file_id);
        }
        if let Some(story) = self.current_story() {
            match &story.content {
                StoryContentView::Photo { sizes } => {
                    shown.extend(sizes.iter().map(|size| size.file_id));
                }
                StoryContentView::Video {
                    thumb_file_id,
                    file_id,
                    ..
                } => {
                    shown.extend(thumb_file_id.iter().chain(file_id).copied());
                }
                StoryContentView::Live { .. } | StoryContentView::Unsupported => {}
            }
        }
        if let Some(session) = self.session() {
            paths.extend(
                shown
                    .iter()
                    .filter_map(|id| session.media.files.get(&id.0))
                    .map(|file| PathBuf::from(file.local.path())),
            );
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_held_until_its_last_hold_drops() {
        let path = Path::new("/quill-test/videos/a.mp4");
        let held = || player_files().iter().filter(|p| *p == path).count();
        let first = FileHold::new(path);
        let second = FileHold::new(path);
        assert_eq!(held(), 2);
        drop(first);
        assert_eq!(held(), 1);
        drop(second);
        assert_eq!(held(), 0);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod app_tests {
    use super::*;
    use crate::ui::screenshot_demo::ScreenshotDemo;
    use gpui_kit::{TestAppContext, px, size};
    use quill::composer::{AttachmentKind, ComposerAttachment};

    #[gpui_kit::test]
    fn the_app_reports_attachments_and_open_players(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let attached = std::env::temp_dir().join("quill-held-attachment.jpg");
        let played = Path::new("/quill-test/videos/open.mp4");
        let window = cx.open_window(size(px(1100.), px(700.)), |window, cx| {
            let demo = ScreenshotDemo::named("ready-chats");
            QuillApp::new_with_demo(window, cx, None, Some(demo))
        });
        let _player = FileHold::new(played);
        let held = window
            .update(cx, |app, _, _| {
                app.seed_demo_attachments(vec![ComposerAttachment {
                    id: Default::default(),
                    path: attached.clone(),
                    kind: AttachmentKind::Photo,
                    file_name: "a.jpg".into(),
                    spoiler: false,
                    extras: Default::default(),
                }]);
                app.files_in_use()
            })
            .expect("the window is open");
        assert!(held.contains(&attached), "{held:?}");
        assert!(held.iter().any(|path| path == played), "{held:?}");
    }

    /// Quill cannot see when the other app lets go of a file.
    #[gpui_kit::test]
    fn a_file_handed_to_the_system_stays_held(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(1100.), px(700.)), |window, cx| {
            let demo = ScreenshotDemo::named("ready-chats");
            QuillApp::new_with_demo(window, cx, None, Some(demo))
        });
        let dir = std::env::temp_dir().join(format!("quill-handed-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let [opened, then, shown, previewed] =
            ["opened", "then", "shown", "previewed"].map(|name| dir.join(name));
        std::fs::write(&previewed, b"x").expect("file");
        let held = window
            .update(cx, |app, window, cx| {
                app.open_file(&opened, "failed", cx);
                app.open_file_then(&then, cx, |_, _, _| {});
                app.reveal_in_folder(&shown, cx);
                app.preview_file(&previewed, "failed", window, cx);
                let previews = window.can_preview_files();
                (app.files_in_use(), previews)
            })
            .expect("the window is open");
        let (held, previews) = held;
        for path in [&opened, &then, &shown] {
            assert!(held.contains(path), "{path:?}: {held:?}");
        }
        assert_eq!(held.contains(&previewed), previews, "{held:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
