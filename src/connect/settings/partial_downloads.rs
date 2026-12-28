//! The files of unfinished downloads, TDLib's `temp` folders, through an
//! automatic cleanup. Leaving `fileTypeUnknown` out of the removal is not
//! enough: TDLib stores a partial download under its final type
//! (`FileDownloader.cpp`) and `FileStatsWorker` takes the type from the file
//! database, so a paused video is removed as a video. Its age is what keeps
//! it: the cleanup skips files written within `immunity_delay`, and TDLib
//! does not check a partial file's time
//! (`check_partial_local_location`: "can't check mtime").
use std::fs::{Metadata, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The partial files made young for one removal; dropping it gives each its
/// age back, so TDLib's daily cleanup still removes old ones.
pub(crate) struct PartialShield(Vec<Shielded>);

struct Shielded {
    path: PathBuf,
    was: SystemTime,
    set: SystemTime,
}

impl PartialShield {
    pub(crate) fn over(dirs: &[PathBuf]) -> Self {
        let mut shielded = Vec::new();
        for_each_file(dirs, |path, meta| {
            let Ok(was) = meta.modified() else {
                return;
            };
            if set_modified(path, SystemTime::now()).is_err() {
                return;
            }
            // As the file system keeps it, to tell a later write apart.
            if let Ok(set) = modified(path) {
                shielded.push(Shielded {
                    path: path.to_path_buf(),
                    was,
                    set,
                });
            }
        });
        Self(shielded)
    }
}

impl Drop for PartialShield {
    fn drop(&mut self) {
        for file in &self.0 {
            // A file written since is a running download's: it keeps its
            // new time.
            if modified(&file.path).is_ok_and(|now| now == file.set) {
                // One that cannot be set back only looks newer than it is.
                let _ = set_modified(&file.path, file.was);
            }
        }
    }
}

/// The bytes the files under `dirs` take, as TDLib counts them.
pub(crate) fn bytes(dirs: &[PathBuf]) -> i64 {
    let mut total: i64 = 0;
    for_each_file(dirs, |_, meta| {
        total = total.saturating_add(allocated(meta));
    });
    total
}

#[cfg(unix)]
fn allocated(meta: &Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    i64::try_from(meta.blocks().saturating_mul(512)).unwrap_or(i64::MAX)
}

#[cfg(not(unix))]
fn allocated(meta: &Metadata) -> i64 {
    i64::try_from(meta.len()).unwrap_or(i64::MAX)
}

fn modified(path: &Path) -> std::io::Result<SystemTime> {
    std::fs::metadata(path)?.modified()
}

fn set_modified(path: &Path, time: SystemTime) -> std::io::Result<()> {
    OpenOptions::new()
        .write(true)
        .open(path)?
        .set_modified(time)
}

/// Every regular file under `dirs`; symlinks are not followed.
fn for_each_file(dirs: &[PathBuf], mut each: impl FnMut(&Path, &Metadata)) {
    let mut left = dirs.to_vec();
    while let Some(dir) = left.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                left.push(entry.path());
            } else if meta.is_file() {
                each(&entry.path(), &meta);
            }
        }
    }
}
