//! Documents the user downloaded from a chat row: when TDLib finishes
//! one, the UI copies it out of TDLib's cache to the user's configured or
//! default download folder (or chosen Save As path) and then removes
//! TDLib's duplicate cache copy via `deleteFile`. Saved destinations are
//! indexed in memory by `file_id` and across restarts by TDLib
//! `remote.unique_id` (`<account_root>/saved_documents.json`).
//!
//! Where the copy goes is decided at the click and travels with the
//! download intent (`DownloadIntents::save_to`), so a cancel, a failure, a
//! removal or the session closing drops it with the intent. A finished one
//! is queued here (`due`); the UI takes the queue and owns each copy while
//! it runs (`ui::folder_saves::FolderCopies`), then notes where it landed
//! (`note_saved`).
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SAVED_DOCUMENTS_FILE: &str = "saved_documents.json";

/// Where the user wants a downloaded document, chosen at the click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveTarget {
    /// Into the download folder set in Settings (or the OS default), named
    /// after the document's own name (`document.file_name`; empty when it
    /// has none: the copy keeps TDLib's cache name). A custom folder that
    /// cannot be reached counts as unset and the file stays in the cache
    /// only.
    Folder { dir: PathBuf, name: String },
    /// The exact path the save dialog returned ("Ask where to save").
    Exact(PathBuf),
}

/// A finished document waiting for its copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSaveDue {
    pub file_id: i32,
    /// The file in TDLib's cache.
    pub source: PathBuf,
    pub target: SaveTarget,
}

#[derive(Clone, Debug, Default)]
pub struct FolderSaves {
    /// Finished documents the UI has not taken yet, in finishing order.
    due: Vec<FolderSaveDue>,
    /// Where the copy of each file was written this session (indexed by
    /// TDLib's session `file_id`).
    saved: HashMap<i32, PathBuf>,
    /// Persisted mapping from `remote.unique_id` to saved copy path, so
    /// saved files remain recognized after `deleteFile` and across
    /// restarts even when session `file_id` values change.
    saved_by_remote: HashMap<String, PathBuf>,
}

impl FolderSaves {
    /// `file_id` finished in TDLib's cache at `source`; copy it to `target`.
    pub(crate) fn push_due(&mut self, file_id: i32, source: PathBuf, target: SaveTarget) {
        if file_id != 0 {
            self.due.push(FolderSaveDue {
                file_id,
                source,
                target,
            });
        }
    }

    /// The finished documents to copy now, oldest first.
    pub fn take_due(&mut self) -> Vec<FolderSaveDue> {
        std::mem::take(&mut self.due)
    }

    pub fn has_due(&self) -> bool {
        !self.due.is_empty()
    }

    /// The copy of `file_id` (and optionally its `remote.unique_id`) was
    /// written to `dest`.
    pub fn note_saved(&mut self, file_id: i32, remote_unique_id: &str, dest: PathBuf) {
        if file_id != 0 {
            self.saved.insert(file_id, dest.clone());
        }
        if !remote_unique_id.is_empty() {
            self.saved_by_remote
                .insert(remote_unique_id.to_string(), dest);
        }
    }

    /// Where the copy of `file_id` was saved, if one was.
    pub fn copy_of(&self, file_id: i32) -> Option<&Path> {
        self.saved.get(&file_id).map(PathBuf::as_path)
    }

    /// Where the copy of `file_id` or `remote_unique_id` was saved, if any.
    pub fn copy_for(&self, file_id: i32, remote_unique_id: Option<&str>) -> Option<&Path> {
        self.copy_of(file_id).or_else(|| {
            remote_unique_id
                .filter(|id| !id.is_empty())
                .and_then(|id| self.saved_by_remote.get(id).map(PathBuf::as_path))
        })
    }

    /// Remove any remembered saved path when the file on disk has been
    /// deleted or moved away.
    pub fn forget_saved(&mut self, file_id: i32, remote_unique_id: Option<&str>) -> bool {
        let removed_id = file_id != 0 && self.saved.remove(&file_id).is_some();
        let removed_remote = remote_unique_id
            .filter(|id| !id.is_empty())
            .is_some_and(|id| self.saved_by_remote.remove(id).is_some());
        removed_id || removed_remote
    }

    /// Replace the persisted `remote.unique_id` map loaded from disk.
    pub fn set_saved_by_remote(&mut self, saved_by_remote: HashMap<String, PathBuf>) {
        self.saved_by_remote = saved_by_remote;
    }

    /// Snapshot of the persisted `remote.unique_id` map for background saving.
    pub fn saved_by_remote_snapshot(&self) -> HashMap<String, PathBuf> {
        self.saved_by_remote.clone()
    }

    /// Per-instance TDLib ids go when the client closes (`saved_by_remote`
    /// remains valid for the same account across restarts).
    pub fn clear(&mut self) {
        self.due.clear();
        self.saved.clear();
    }

    /// Drop everything, including persisted remote mappings (used on logout).
    pub fn clear_persisted(&mut self) {
        self.clear();
        self.saved_by_remote.clear();
    }
}

/// Load `<account_root>/saved_documents.json` and prune missing files.
/// Runs once when an account session opens.
pub fn load_saved_documents(account_root: &Path) -> HashMap<String, PathBuf> {
    let path = account_root.join(SAVED_DOCUMENTS_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return HashMap::new();
    };
    let Ok(mut map) = serde_json::from_slice::<HashMap<String, PathBuf>>(&bytes) else {
        return HashMap::new();
    };
    map.retain(|remote, dest| !remote.is_empty() && dest.is_file());
    map
}

/// Atomically persist `<account_root>/saved_documents.json`.
pub fn save_saved_documents(
    account_root: &Path,
    entries: &HashMap<String, PathBuf>,
) -> std::io::Result<()> {
    let path = account_root.join(SAVED_DOCUMENTS_FILE);
    if entries.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        };
    }
    crate::settings::write_json_atomic(&path, entries)
}

/// Remove `<account_root>/saved_documents.json` on logout or account wipe.
pub fn forget_saved_documents(account_root: &Path) {
    let _ = std::fs::remove_file(account_root.join(SAVED_DOCUMENTS_FILE));
}

/// Whether `<account_root>/saved_documents.json` is still on disk.
pub fn has_saved_documents(account_root: &Path) -> bool {
    account_root.join(SAVED_DOCUMENTS_FILE).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> SaveTarget {
        SaveTarget::Folder {
            dir: PathBuf::from("/dl"),
            name: name.to_string(),
        }
    }

    #[test]
    fn due_documents_are_taken_once_in_finishing_order() {
        let mut saves = FolderSaves::default();
        saves.push_due(9, PathBuf::from("/td/b"), folder("b.pdf"));
        saves.push_due(3, PathBuf::from("/td/a"), folder("a.pdf"));
        saves.push_due(0, PathBuf::from("/td/z"), folder("z.pdf"));
        let ids: Vec<i32> = saves.take_due().iter().map(|due| due.file_id).collect();
        assert_eq!(ids, [9, 3]);
        assert!(saves.take_due().is_empty());
    }

    #[test]
    fn a_saved_copy_is_remembered_and_survives_clear_via_remote_unique_id() {
        let mut saves = FolderSaves::default();
        saves.note_saved(3, "rem-3", PathBuf::from("/dl/c.pdf"));
        assert_eq!(saves.copy_of(3), Some(Path::new("/dl/c.pdf")));
        assert_eq!(
            saves.copy_for(3, Some("rem-3")),
            Some(Path::new("/dl/c.pdf"))
        );
        saves.push_due(4, PathBuf::from("/td/d"), folder("d.pdf"));
        saves.clear();
        assert_eq!(saves.copy_of(3), None);
        assert_eq!(
            saves.copy_for(99, Some("rem-3")),
            Some(Path::new("/dl/c.pdf"))
        );
        assert!(!saves.has_due());
        assert!(saves.forget_saved(99, Some("rem-3")));
        assert_eq!(saves.copy_for(99, Some("rem-3")), None);
    }

    #[test]
    fn saved_documents_round_trip_and_prune_missing_files() {
        let root = std::env::temp_dir().join(format!(
            "quill-saved-docs-{}",
            crate::clock::SystemTime::now()
                .duration_since(crate::clock::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&root).unwrap();
        let present = root.join("kept.pdf");
        std::fs::write(&present, b"pdf").unwrap();
        let gone = root.join("gone.pdf");
        let mut map = HashMap::new();
        map.insert("r1".to_string(), present.clone());
        map.insert("r2".to_string(), gone);
        save_saved_documents(&root, &map).unwrap();
        let loaded = load_saved_documents(&root);
        assert_eq!(loaded.get("r1"), Some(&present));
        assert!(!loaded.contains_key("r2"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
