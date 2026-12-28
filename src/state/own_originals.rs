//! Originals of files this account gave to TDLib. TDLib keeps one record
//! per remote file, so every message that carries such a file, whoever sent
//! it, reports your original as the local copy, wherever it is: it shows
//! from there while it exists, and once it is gone or changed the file is
//! treated as not downloaded, so it loads from Telegram like anyone else's
//! (tdesktop `Core::FileLocation::check`).
//!
//! A sender cannot choose such a path (TDLib ba53e6ae, `FileManager`):
//! server objects carry none; what TDLib downloads or generates goes into
//! its own folders under a cleaned file name (`create_from_temp`); and a
//! path elsewhere comes only from `inputFileLocal`, which only this account
//! sends.

use super::Session;
use crate::ids::FileId;
use crate::telegram::envelope::{LocalFileState, ParsedFile};
use std::path::{Path, PathBuf};

/// What Quill last saw of the local copy of a file you sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginalFile {
    /// Not looked at on disk yet.
    Unseen,
    /// The copy TDLib names, as it was on disk.
    Seen(Stamp),
    /// The copy TDLib names is gone or changed. TDLib finds that out when
    /// asked to download: it reports that it dropped the copy and answers
    /// the ask, both idle, before the transfer starts, so until it does
    /// start an idle report does not end the request.
    Gone(Option<Stamp>),
}

impl OriginalFile {
    fn stamp(&self) -> Option<&Stamp> {
        match self {
            Self::Seen(stamp) | Self::Gone(Some(stamp)) => Some(stamp),
            Self::Unseen | Self::Gone(None) => None,
        }
    }
}

/// A file as it is on disk (tdesktop `Core::FileLocation`: path, size and
/// modification time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    path: String,
    /// The file the path leads to.
    target: PathBuf,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl Stamp {
    /// `path` now, or `None` when no file is there.
    fn of(path: &str) -> Option<Self> {
        let (target, len, modified) = if cfg!(target_arch = "wasm32") {
            (PathBuf::from(path), 0, None)
        } else {
            let target = std::fs::canonicalize(path).ok()?;
            let meta = std::fs::metadata(&target)
                .ok()
                .filter(|meta| meta.is_file())?;
            (target, meta.len(), meta.modified().ok())
        };
        Some(Self {
            path: path.to_owned(),
            target,
            len,
            modified,
        })
    }
}

impl Session {
    /// The folders TDLib keeps this account's downloads in. A local copy
    /// outside them is an original.
    pub fn set_media_folders(&mut self, folders: Vec<PathBuf>) {
        // TDLib reports resolved paths, also for a folder it makes later.
        let resolved = folders.iter().filter_map(|folder| resolved(folder));
        self.media.folders = folders
            .iter()
            .cloned()
            .chain(resolved)
            .map(|folder| comparable(&folder, cfg!(windows)))
            .collect();
    }

    /// [`Self::remember_files`] for the files of a message.
    pub(crate) fn remember_message_files(&mut self, files: &[ParsedFile]) {
        // One at a time: taking a file in may let others go, and their
        // entries with them.
        for file in files {
            self.media
                .originals
                .entry(file.id.0)
                .or_insert(OriginalFile::Unseen);
            self.remember_files(std::slice::from_ref(file));
        }
    }

    /// Keep the record as small as the file map: an entry for a file the map
    /// let go stays only when a copy outside the media folders was seen.
    pub(crate) fn forget_unseen_originals(&mut self) {
        let media = &mut self.media;
        let files = &media.files;
        media
            .originals
            .retain(|id, state| *state != OriginalFile::Unseen || files.contains_key(id));
    }

    /// Look at the disk for a message's file kept outside the media
    /// folders, as `file` arrives: allow the
    /// copy TDLib names to be shown, or, when it is no longer the file that
    /// was there, take it out of `file`. `true` in the second case. A copy
    /// changed while Quill was closed is TDLib's to find: it compares size
    /// and time when the message is viewed.
    pub(crate) fn check_original(&mut self, file: &mut ParsedFile) -> bool {
        let Some(state) = self.media.originals.get_mut(&file.id.0) else {
            return false;
        };
        let Some(path) = file.usable_path() else {
            match state {
                _ if file.local.is_downloading_active() => *state = OriginalFile::Unseen,
                // TDLib dropped it before Quill looked.
                OriginalFile::Seen(seen) => *state = OriginalFile::Gone(Some(seen.clone())),
                OriginalFile::Unseen | OriginalFile::Gone(_) => {}
            }
            return false;
        };
        // TDLib's own copies are the media folders' business. No folders
        // (no client): nothing is an original.
        let folders = &self.media.folders;
        let cached = comparable(Path::new(path), cfg!(windows));
        if folders.is_empty() || folders.iter().any(|folder| cached.starts_with(folder)) {
            *state = OriginalFile::Unseen;
            return false;
        }
        let seen = state.stamp().filter(|seen| seen.path == path).cloned();
        match Stamp::of(path) {
            Some(now) if seen.as_ref().is_none_or(|seen| *seen == now) => {
                crate::local_path::allow_own_original(path, &now.target);
                *state = OriginalFile::Seen(now);
                false
            }
            // Being sent: TDLib answers for the file it reads.
            _ if file.local.is_uploading() => false,
            now => {
                let target = now.as_ref().map(|now| now.target.as_path());
                crate::local_path::forget_own_original(path, target);
                *state = OriginalFile::Gone(seen);
                forget_copy(file);
                true
            }
        }
    }

    /// Before an explicit click uses `file_id`: an original may have been
    /// moved or deleted since TDLib last reported it. `true` when it was,
    /// and the file now counts as not downloaded.
    pub fn drop_missing_original(&mut self, file_id: FileId) -> bool {
        if !self.media.originals.contains_key(&file_id.0) {
            return false;
        }
        let Some(mut file) = self.media.files.get(&file_id.0).cloned() else {
            return false;
        };
        let path = file.local.path().to_owned();
        if !self.check_original(&mut file) {
            return false;
        }
        crate::local_path::invalidate_display_path(&path);
        self.media.files.insert(file);
        self.revision = self.revision.saturating_add(1);
        true
    }
}

/// `path` as two spellings of one place compare: without the `\\?\` prefix
/// canonical Windows paths carry, and in one case on Windows.
fn comparable(path: &Path, windows: bool) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    let plain = crate::platform::without_verbatim_prefix(text);
    if windows {
        plain.to_lowercase().into()
    } else {
        plain.into()
    }
}

/// `folder` with its links resolved, as far as it exists so far.
fn resolved(folder: &Path) -> Option<PathBuf> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let mut missing = Vec::new();
    let mut existing = folder;
    loop {
        if let Ok(real) = std::fs::canonicalize(existing) {
            return Some(
                missing
                    .iter()
                    .rev()
                    .fold(real, |path, name| path.join(name)),
            );
        }
        missing.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

fn forget_copy(file: &mut ParsedFile) {
    file.local = LocalFileState::Absent {
        can_download: file.local.can_be_downloaded(),
    };
}

#[cfg(test)]
mod tests {
    use super::comparable;
    use std::path::Path;

    #[test]
    fn windows_spellings_of_one_folder_compare_equal() {
        let windows = |path: &str| comparable(Path::new(path), true);
        assert_eq!(
            windows(r"\\?\C:\Users\Ann\Files"),
            windows(r"c:\users\ann\files")
        );
        let unix = |path: &str| comparable(Path::new(path), false);
        assert_ne!(unix("/home/Ann"), unix("/home/ann"));
    }
}
