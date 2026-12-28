//! The originals of files you sent. TDLib reports the file you picked as
//! their local copy, outside the account's media folders, so the sandbox
//! allows those exact paths and nothing around them. A path is listed while
//! its file is there, with the file it led to: one that has since become a
//! link elsewhere is not followed.

use crate::locks::RwLockExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

/// Listed path → the file it led to when it was found.
static ORIGINALS: LazyLock<RwLock<HashMap<String, PathBuf>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Let [`super::sandboxed_display_path`] show `path`, a local copy TDLib
/// reports for a message's file (`state::own_originals` decides which), as
/// long as it leads to `target`, the file just found there.
pub(crate) fn allow_own_original(path: &str, target: &Path) {
    if ORIGINALS
        .read_or_recover()
        .get(path)
        .is_some_and(|listed| listed == target)
    {
        return;
    }
    ORIGINALS
        .write_or_recover()
        .insert(path.to_owned(), target.to_path_buf());
    super::invalidate_display_path(path);
}

/// Take `path` off the list unless it still leads to `target`, the file
/// there now (`None`: no file). A file changed in place stays listed: TDLib
/// keeps one file per path and modification time, so a newer message may
/// show the new content under the same path.
pub(crate) fn forget_own_original(path: &str, target: Option<&Path>) {
    let mut originals = ORIGINALS.write_or_recover();
    if originals
        .get(path)
        .is_some_and(|listed| Some(listed.as_path()) != target)
    {
        originals.remove(path);
        drop(originals);
        super::invalidate_display_path(path);
    }
}

/// Whether `path` is listed and still leads to `file`, its canonical form.
pub(super) fn is_own_original(path: &str, file: &Path) -> bool {
    ORIGINALS
        .read_or_recover()
        .get(path)
        .is_some_and(|listed| listed == file)
}

pub(super) fn is_listed(path: &str) -> bool {
    ORIGINALS.read_or_recover().contains_key(path)
}
