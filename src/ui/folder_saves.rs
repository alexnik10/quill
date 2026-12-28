//! A document downloaded from a chat row also lands where the user saves
//! files (Telegram Desktop `DocumentSaveClickHandler`, which saves to
//! `Core::App().settings().downloadPath()`): the folder set in Settings ›
//! Data and Storage, or the path "Ask where to save each file" asks for at
//! the click. With neither, the file stays in TDLib's cache as before.
//! TDLib's copy always stays, so every surface that reads the file map
//! keeps working; Open and Show in folder prefer the saved copy.
//!
//! The target is chosen at the click and travels with the download intent
//! (`quill::state::SaveTarget`, `DownloadIntents::save_to`). This module
//! owns the two stages that run in the UI: the save dialog and the copy
//! (`FolderCopies`), each holding its task, so a newer one for the same
//! file or the account leaving the screen cancels it.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::message_media::DocOrigin;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::FileId;
use quill::lang::{keys, tr_with};
use quill::state::{FolderSaveDue, SaveTarget};
use quill::telegram::envelope::MessageContent;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One document's save work that runs in the UI.
enum FolderCopy {
    /// The save dialog is open; the download starts once it answers.
    Asking { _task: Task<()> },
    /// The finished file is being copied off the UI thread.
    Copying { _task: Task<()> },
}

/// The save dialogs and copies of the account on screen, by file id. An
/// `OnScreen` field: they go with the screen, and a dropped task never
/// answers.
#[derive(Default)]
pub(super) struct FolderCopies {
    by_file: HashMap<i32, FolderCopy>,
}

impl FolderCopies {
    fn is_asking(&self, file_id: i32) -> bool {
        matches!(self.by_file.get(&file_id), Some(FolderCopy::Asking { .. }))
    }

    /// The stage of `file_id` answered: its task is the one running this
    /// answer, so it is let finish instead of dropped mid-poll.
    fn finish(&mut self, file_id: i32) {
        if let Some(FolderCopy::Asking { _task: task } | FolderCopy::Copying { _task: task }) =
            self.by_file.remove(&file_id)
        {
            task.detach();
        }
    }
}

/// The copies end with the screen: nothing to say through the client.
impl crate::ui::on_screen::Farewell for FolderCopies {}

/// How the save dialog answered.
enum SaveAnswer {
    Path(PathBuf),
    /// The user closed it: nothing downloads, as in Telegram Desktop.
    Closed,
    /// It could not open.
    NoDialog,
}

/// How a copy ended, worked out off the UI thread.
enum CopyOutcome {
    /// Written to `dest`; `downloads` is the folder the note names.
    Saved {
        dest: PathBuf,
        downloads: Option<PathBuf>,
    },
    /// The download folder cannot be reached: it counts as unset, and the
    /// file stays in TDLib's cache only.
    NoFolder,
    Failed(std::io::Error),
}

fn run_copy_with_default(
    source: &Path,
    target: SaveTarget,
    os_default: Option<&Path>,
) -> CopyOutcome {
    let copied = match target {
        SaveTarget::Folder { dir, name } => {
            // A custom folder that vanished between click and completion
            // counts as unset; the default OS downloads folder can be created.
            if !dir.is_dir() && os_default != Some(dir.as_path()) {
                return CopyOutcome::NoFolder;
            }
            quill::media_viewer::save_file_in_dir_as(source, &dir, &name)
        }
        SaveTarget::Exact(dest) => std::fs::copy(source, &dest).map(|_| dest),
    };
    match copied {
        Ok(dest) => CopyOutcome::Saved {
            dest,
            downloads: quill::media_viewer::downloads_dir(),
        },
        Err(err) => CopyOutcome::Failed(err),
    }
}

fn run_copy(source: &Path, target: SaveTarget) -> CopyOutcome {
    let os_dir = quill::media_viewer::os_downloads_dir();
    run_copy_with_default(source, target, os_dir.as_deref())
}

#[derive(Debug, PartialEq, Eq)]
enum DocumentDownloadPlan {
    Ask { dir: Option<PathBuf>, name: String },
    Save(SaveTarget),
    CacheOnly,
}

fn plan_document_download(
    ask_download_path: bool,
    target_dir: Option<PathBuf>,
    name: Option<String>,
) -> DocumentDownloadPlan {
    match (name, target_dir) {
        (Some(name), dir) if ask_download_path => DocumentDownloadPlan::Ask { dir, name },
        (Some(name), Some(dir)) => DocumentDownloadPlan::Save(SaveTarget::Folder { dir, name }),
        _ => DocumentDownloadPlan::CacheOnly,
    }
}

impl QuillApp {
    /// The download disc (or name) of a document row: download it, and
    /// copy it where the user saves files once it finishes.
    pub(super) fn request_document_download(
        &mut self,
        file_id: FileId,
        origin: DocOrigin,
        cx: &mut Context<Self>,
    ) {
        let prefs = quill::file_prefs::current();
        let target_dir = quill::media_viewer::downloads_dir();
        let wants_copy = prefs.ask_download_path || target_dir.is_some();
        let name = if wants_copy {
            self.savable_document_name(origin)
        } else {
            None
        };
        let sponsored = origin.sponsored();
        match plan_document_download(prefs.ask_download_path, target_dir, name) {
            DocumentDownloadPlan::Ask { dir, name } => {
                self.ask_where_to_save(file_id, origin, &name, dir, cx);
            }
            DocumentDownloadPlan::Save(target) => {
                self.request_media_download_to(file_id, sponsored, Some(target), cx);
            }
            DocumentDownloadPlan::CacheOnly => {
                self.request_media_download(file_id, sponsored, cx);
            }
        }
    }

    /// The name to save the document under (empty: TDLib's cache name), or
    /// `None` when it may not be copied out: a chat with protected
    /// content, a message TDLib says cannot be saved, a self-destructing or
    /// one-time message, or a message no longer loaded.
    fn savable_document_name(&self, origin: DocOrigin) -> Option<String> {
        let DocOrigin::Message(chat_id, message_id) = origin else {
            return Some(String::new());
        };
        let session = self.session()?;
        if session.chat_has_protected_content(chat_id) {
            return None;
        }
        let message = session.loaded_message(chat_id, message_id)?;
        // Per-message protection (a bot's `protect_content`), when the
        // message's properties are known, as Save As reads them.
        let unsavable = session
            .messages
            .menu_actions
            .get(chat_id, message_id)
            .is_some_and(|actions| !actions.can_be_saved);
        if unsavable || message.self_destruct.is_some() || message.ephemeral.is_some() {
            return None;
        }
        match &message.content {
            MessageContent::Document(doc) => Some(doc.file_name.clone()),
            _ => Some(String::new()),
        }
    }

    /// "Ask where to save each file": the dialog opens at the click, as in
    /// Telegram Desktop; the download starts once a path is chosen, and a
    /// closed dialog downloads nothing.
    fn ask_where_to_save(
        &mut self,
        file_id: FileId,
        origin: DocOrigin,
        name: &str,
        dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.folder_copies.is_asking(file_id.0) {
            return;
        }
        // No stat here: the dialog itself copes with a folder that is gone.
        let dir = dir
            .or_else(quill::media_viewer::os_downloads_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let suggested = if name.is_empty() {
            "file".to_string()
        } else {
            quill::export::names::safe_file_name(name)
        };
        let picker = cx.prompt_for_new_path(&dir, Some(&suggested));
        // screen-scope: the dialog belongs to the account on screen, and
        // its answer to no chat window.
        // window-scope: the download looks the file's message up in every
        // window's rows (`all_loaded_messages`).
        let task = self.spawn_screen(cx, async move |this, cx| {
            // No dialog at all (a Linux desktop without a file chooser
            // portal): download to the cache, so the click is not lost.
            let answer = match picker.await {
                Ok(Ok(Some(dest))) => SaveAnswer::Path(dest),
                Ok(Ok(None)) => SaveAnswer::Closed,
                Ok(Err(_)) | Err(_) => SaveAnswer::NoDialog,
            };
            let _ = this.update(cx, |this, cx| {
                this.answer_save_dialog(file_id, origin, answer, cx)
            });
        });
        self.folder_copies
            .by_file
            .insert(file_id.0, FolderCopy::Asking { _task: task });
    }

    fn answer_save_dialog(
        &mut self,
        file_id: FileId,
        origin: DocOrigin,
        answer: SaveAnswer,
        cx: &mut Context<Self>,
    ) {
        self.folder_copies.finish(file_id.0);
        let dest = match answer {
            SaveAnswer::Path(dest) => dest,
            SaveAnswer::Closed => return,
            SaveAnswer::NoDialog => {
                self.request_media_download(file_id, origin.sponsored(), cx);
                return;
            }
        };
        self.drop_missing_original(file_id);
        // Finished while the dialog was open (another surface asked for
        // it): copy it now.
        let cached = self
            .session()
            .and_then(|s| s.file(file_id))
            .and_then(|file| file.usable_path())
            .map(PathBuf::from);
        match cached {
            Some(source) => self.start_copy(
                FolderSaveDue {
                    file_id: file_id.0,
                    source,
                    target: SaveTarget::Exact(dest),
                },
                cx,
            ),
            None => self.request_media_download_to(
                file_id,
                origin.sponsored(),
                Some(SaveTarget::Exact(dest)),
                cx,
            ),
        }
    }

    /// Resolve a document path for an explicit user click (Open, Show in
    /// folder, Save As), pruning a stale entry if the user deleted or moved
    /// the saved file outside Quill.
    pub(super) fn document_local_path_or_prune(
        &mut self,
        file_id: FileId,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let remote = self
            .session()
            .and_then(|s| s.file(file_id))
            .map(|f| f.remote_unique_id.clone())
            .unwrap_or_default();
        let copy = self
            .session()
            .and_then(|s| s.media.folder_saves.copy_for(file_id.0, Some(&remote)))
            .map(Path::to_path_buf);
        if let Some(copy) = copy {
            if copy.is_file() {
                return Some(copy);
            }
            self.forget_saved_document(file_id, &remote, cx);
        }
        self.drop_missing_original(file_id);
        self.session()?
            .file(file_id)
            .and_then(|file| file.usable_path())
            .map(PathBuf::from)
    }

    fn forget_saved_document(
        &mut self,
        file_id: FileId,
        remote_unique_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            if live
                .driver
                .session
                .media
                .folder_saves
                .forget_saved(file_id.0, Some(remote_unique_id))
            {
                let root = live.driver.account_root().to_path_buf();
                let snapshot = live
                    .driver
                    .session
                    .media
                    .folder_saves
                    .saved_by_remote_snapshot();
                cx.background_executor()
                    .spawn(async move {
                        let _ = quill::state::save_saved_documents(&root, &snapshot);
                    })
                    .detach();
                cx.notify();
            }
        } else if let Some(demo) = self.demo_session.as_mut()
            && demo
                .media
                .folder_saves
                .forget_saved(file_id.0, Some(remote_unique_id))
        {
            cx.notify();
        }
    }

    /// Copy the documents that finished since the last poll.
    pub(super) fn save_finished_documents(&mut self, cx: &mut Context<Self>) {
        let due = match self.live.as_mut() {
            Some(live) if live.driver.session.media.folder_saves.has_due() => {
                live.driver.session.media.folder_saves.take_due()
            }
            _ => return,
        };
        for save in due {
            self.start_copy(save, cx);
        }
    }

    /// A newer copy of the same file replaces (and cancels) an older one.
    fn start_copy(&mut self, save: FolderSaveDue, cx: &mut Context<Self>) {
        let FolderSaveDue {
            file_id,
            source,
            target,
        } = save;
        // screen-scope: the copy belongs to the account on screen, and its
        // result to no chat window.
        let task = self.spawn_screen(cx, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { run_copy(&source, target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_document_copy(file_id, outcome, cx)
            });
        });
        self.folder_copies
            .by_file
            .insert(file_id, FolderCopy::Copying { _task: task });
    }

    fn finish_document_copy(&mut self, file_id: i32, outcome: CopyOutcome, cx: &mut Context<Self>) {
        self.folder_copies.finish(file_id);
        let note = match outcome {
            CopyOutcome::Saved { dest, downloads } => {
                let note = quill::media_viewer::saved_note(&dest, downloads.as_deref());
                if let Some(live) = self.live.as_mut() {
                    let remote = live
                        .driver
                        .session
                        .file(FileId(file_id))
                        .map(|file| file.remote_unique_id.clone())
                        .unwrap_or_default();
                    live.driver
                        .session
                        .media
                        .folder_saves
                        .note_saved(file_id, &remote, dest);
                    let root = live.driver.account_root().to_path_buf();
                    let snapshot = live
                        .driver
                        .session
                        .media
                        .folder_saves
                        .saved_by_remote_snapshot();
                    cx.background_executor()
                        .spawn(async move {
                            let _ = quill::state::save_saved_documents(&root, &snapshot);
                        })
                        .detach();
                    // Release TDLib's duplicate cache file now that the saved
                    // copy is recorded and persisted.
                    let _ = live.driver.delete_cached_file(FileId(file_id));
                }
                StatusNote::info(note)
            }
            CopyOutcome::NoFolder => return,
            CopyOutcome::Failed(err) => {
                log::warn!("could not copy document {file_id} to the download folder: {err}");
                StatusNote::error(tr_with(
                    keys::Q_PREFS_COULDNT_SAVE,
                    &[("err", &err.to_string())],
                ))
            }
        };
        self.set_note(note);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CopyOutcome, DocumentDownloadPlan, SaveTarget, plan_document_download,
        run_copy_with_default,
    };
    use std::path::PathBuf;

    #[test]
    fn default_download_dir_uses_resolved_downloads_dir_matching_settings() {
        let default_dir = PathBuf::from("/Users/test/Downloads");
        let plan = plan_document_download(false, Some(default_dir.clone()), Some("a.pdf".into()));
        assert_eq!(
            plan,
            DocumentDownloadPlan::Save(SaveTarget::Folder {
                dir: default_dir,
                name: "a.pdf".into(),
            })
        );
        // Protected content (`name == None`) downloads to TDLib's cache only.
        assert_eq!(
            plan_document_download(false, Some(PathBuf::from("/Users/test/Downloads")), None),
            DocumentDownloadPlan::CacheOnly
        );
    }

    #[test]
    fn run_copy_creates_missing_default_dir_but_rejects_missing_custom_dir() {
        let base = std::env::temp_dir().join(format!(
            "quill-run-copy-{}",
            quill::clock::SystemTime::now()
                .duration_since(quill::clock::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        assert!(std::fs::create_dir_all(&base).is_ok());
        let src = base.join("cache.bin");
        assert!(std::fs::write(&src, b"hello").is_ok());

        let custom_missing = base.join("unmounted");
        let outcome = run_copy_with_default(
            &src,
            SaveTarget::Folder {
                dir: custom_missing,
                name: "doc.pdf".into(),
            },
            Some(&base.join("Downloads")),
        );
        assert!(matches!(outcome, CopyOutcome::NoFolder));

        let default_dl = base.join("Downloads");
        let outcome = run_copy_with_default(
            &src,
            SaveTarget::Folder {
                dir: default_dl.clone(),
                name: "doc.pdf".into(),
            },
            Some(&default_dl),
        );
        assert!(
            matches!(outcome, CopyOutcome::Saved { .. }),
            "expected default downloads folder copy to succeed"
        );
        if let CopyOutcome::Saved { dest, .. } = outcome {
            assert_eq!(dest, default_dl.join("doc.pdf"));
            assert_eq!(
                std::fs::read(&dest).ok().as_deref(),
                Some(b"hello".as_slice())
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
