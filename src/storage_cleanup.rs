//! When to clean the local cache up to the storage limits, and what with.
//! TDLib's own optimizer runs at most once a day, so Quill asks for the
//! cleanup itself (`optimizeStorage`) when a limit changes, at the start of
//! a session and after downloads push the usage over, the way Telegram
//! Desktop's `lib_storage` cache prunes. One [`Cleaner`] per account, pure:
//! the driver (`connect::settings::storage_cleanup`) sends what
//! [`Cleaner::advance`] asks for and the reducer records the answers. See
//! docs/decisions/storage-limit-enforcement.md.
#![deny(clippy::indexing_slicing)]

use crate::clock::{Duration, Instant};
use crate::ids::RequestId;
use crate::storage_limits::{KEEP_FOREVER_SECS, UNLIMITED_FILE_COUNT};
use crate::telegram::envelope::StorageFileTypeStats;
use std::path::{Component, Path, PathBuf};

/// From the first look at an account's limits to its cleanup: the answers
/// that came with Ready settle first.
const START_DELAY: Duration = Duration::from_secs(5);
/// After a limit changed, so the four options of one change make one run.
const CHANGE_DELAY: Duration = Duration::from_secs(1);
/// From a finished download to the usage check, so a burst makes one.
const DOWNLOAD_DELAY: Duration = Duration::from_secs(30);
/// Between two cleanups that downloads lead to.
const DOWNLOAD_GAP: Duration = Duration::from_secs(5 * 60);
/// The waits before trying again what was left over. The first is longer
/// than [`IMMUNITY_SECS`].
const RETRIES: [Duration; 3] = [
    Duration::from_secs(6 * 60),
    Duration::from_secs(30 * 60),
    Duration::from_secs(2 * 60 * 60),
];
/// Files written this recently stay (`immunity_delay`): long enough for a
/// download to be opened or saved to a folder.
pub const IMMUNITY_SECS: i32 = 5 * 60;
/// A size no cache reaches: no size limit in `optimizeStorage`.
const ANY_SIZE: i64 = 1 << 52;

/// The `fileType`s a cleanup may remove, each with the folder TDLib keeps it
/// in (`get_file_type_name`). Left out: unfinished downloads
/// ([`PARTIAL`]), which count neither way; secret chat files and
/// self-destructing media, which the server may not give out again, and the
/// chat backgrounds and notification sounds (TDLib's own cleanup keeps
/// them too), which are used where there is no time to fetch them again.
/// What is left out still counts: the rest has to fit in what it leaves.
const REMOVABLE: [(&str, &str); 14] = [
    ("fileTypeThumbnail", "thumbnails"),
    ("fileTypeProfilePhoto", "profile_photos"),
    ("fileTypePhoto", "photos"),
    ("fileTypePhotoStory", "stories"),
    ("fileTypeVoiceNote", "voice"),
    ("fileTypeVideo", "videos"),
    ("fileTypeVideoStory", "stories"),
    ("fileTypeDocument", "documents"),
    ("fileTypeSticker", "stickers"),
    ("fileTypeAudio", "music"),
    ("fileTypeAnimation", "animations"),
    ("fileTypeVideoNote", "video_notes"),
    ("fileTypeSecure", "passport"),
    ("fileTypeLivePhotoVideo", "photos"),
];

/// Files in `temp` TDLib knows no type for.
const PARTIAL: &str = "fileTypeUnknown";

/// The limits a cleanup enforces: bytes and seconds, `None` for no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub size: Option<i64>,
    pub keep: Option<i64>,
}

impl Limits {
    fn none(self) -> bool {
        self.size.is_none() && self.keep.is_none()
    }
}

/// Where the account's cleanup stands. `attempt` counts the retries of one
/// run. The `...ing` stages wait for the answer to `request`; the others
/// wait for their time or for the driver's next tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    /// A download finished; the usage is checked at `due`.
    Watching {
        due: Instant,
    },
    /// `getStorageStatisticsFast` is out.
    Checking {
        request: RequestId,
    },
    Checked {
        files_size: i64,
    },
    /// A cleanup starts at `due`.
    Waiting {
        due: Instant,
        attempt: u8,
    },
    /// `getStorageStatistics` is out: what is there.
    Scanning {
        request: RequestId,
        attempt: u8,
    },
    Scanned {
        total: i64,
        kept: i64,
        attempt: u8,
    },
    /// `optimizeStorage` is out.
    Removing {
        request: RequestId,
        attempt: u8,
    },
    /// TDLib says `left` bytes remain. It counts a file it failed to delete
    /// as gone, so the folders are read again.
    Removed {
        request: RequestId,
        left: i64,
        attempt: u8,
    },
    Verifying {
        request: RequestId,
        left: i64,
        attempt: u8,
    },
    Verified {
        total: i64,
        left: i64,
        attempt: u8,
    },
    Failed {
        attempt: u8,
    },
}

/// What the driver sends next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Fast,
    Scan,
    Remove {
        size: i64,
        ttl: i32,
        count: i32,
        file_types: Vec<&'static str>,
    },
    Verify,
}

/// Whether the files that are kept reach the size limit on their own. Then
/// no removal gets under it, so one run empties the rest and there is no
/// other until the limit changes or they fit again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum KeptFiles {
    #[default]
    Fit,
    /// They do not, and that one run is under way.
    Emptying,
    /// It ran.
    Emptied,
}

#[derive(Debug, Clone, Default)]
pub struct Cleaner {
    stage: Stage,
    /// The limits the last run was for; `None` before the first look.
    acted_on: Option<Limits>,
    /// Downloads finished, and how many of them the last check covered.
    downloads: u64,
    checked: u64,
    last_run: Option<Instant>,
    /// The usage the last run left over the limit (0 when under): downloads
    /// count again once they add a twentieth of the limit to it.
    floor: i64,
    kept_files: KeptFiles,
    /// The unfinished downloads' bytes at the last folder scan: those are in
    /// TDLib's running count, ones begun since are not.
    partial_counted: i64,
    /// The unfinished downloads' bytes when the removal went out.
    partial_at_removal: i64,
}

fn after(now: Instant, wait: Duration) -> Instant {
    now.checked_add(wait).unwrap_or(now)
}

impl Cleaner {
    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// [`Cleaner::advance`] compares a total next.
    pub fn reads_partial(&self) -> bool {
        matches!(
            self.stage,
            Stage::Checked { .. } | Stage::Scanned { .. } | Stage::Verified { .. }
        )
    }

    /// The request whose answer the stage waits for.
    pub fn request(&self) -> Option<RequestId> {
        match self.stage {
            Stage::Checking { request }
            | Stage::Scanning { request, .. }
            | Stage::Removing { request, .. }
            | Stage::Verifying { request, .. } => Some(request),
            _ => None,
        }
    }

    /// The request a usage page opened now can wait on: it answers with the
    /// usage, and a request of its own would cancel the cleanup
    /// (`StorageManager::get_storage_stats`).
    pub fn statistics_request(&self) -> Option<RequestId> {
        match self.stage {
            Stage::Scanning { request, .. }
            | Stage::Removing { request, .. }
            | Stage::Verifying { request, .. } => Some(request),
            _ => None,
        }
    }

    pub fn downloaded(&mut self) {
        self.downloads = self.downloads.wrapping_add(1);
    }

    /// When the driver has something to do without an answer arriving.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        match self.stage {
            Stage::Checked { .. }
            | Stage::Scanned { .. }
            | Stage::Removed { .. }
            | Stage::Verified { .. }
            | Stage::Failed { .. } => Some(now),
            Stage::Idle if self.downloads != self.checked => Some(now),
            Stage::Waiting { attempt, .. } if attempt > 0 && self.downloads != self.checked => {
                Some(now)
            }
            Stage::Watching { due } | Stage::Waiting { due, .. } => Some(due),
            Stage::Idle
            | Stage::Checking { .. }
            | Stage::Scanning { .. }
            | Stage::Removing { .. }
            | Stage::Verifying { .. } => None,
        }
    }

    /// Settle what arrived and what is due at `now`: the request to send, if
    /// any. `held` are the folders whose files are in use, `partial` the
    /// bytes of unfinished downloads, which no total is compared with: they
    /// are not removed ([`Cleaner::reads_partial`] says when it is read).
    pub fn advance(
        &mut self,
        now: Instant,
        limits: Limits,
        held: &[&str],
        partial: i64,
    ) -> Option<Ask> {
        // A run that is out, or whose result is still to be checked, ends
        // first.
        let settled = self.request().is_none() && !matches!(self.stage, Stage::Removed { .. });
        if settled && self.acted_on != Some(limits) {
            self.relimit(now, limits);
        }
        match self.stage {
            Stage::Idle => {
                if self.downloads != self.checked && limits.size.is_some() {
                    self.stage = Stage::Watching {
                        due: after(now, DOWNLOAD_DELAY),
                    };
                }
                self.checked = self.downloads;
                None
            }
            Stage::Watching { due } if due <= now => {
                self.checked = self.downloads;
                Some(Ask::Fast)
            }
            Stage::Checked { files_size } => {
                let files_size = files_size
                    .saturating_sub(partial.min(self.partial_counted))
                    .max(0);
                let over = limits.size.is_some_and(|limit| {
                    files_size > limit
                        && (self.floor == 0 || files_size > self.floor.saturating_add(limit / 20))
                });
                self.stage = match over {
                    true => Stage::Waiting {
                        due: self.spaced(now),
                        attempt: 0,
                    },
                    false => Stage::Idle,
                };
                None
            }
            Stage::Waiting { due, .. } if due <= now => Some(Ask::Scan),
            // A download does not sit out a long retry wait.
            Stage::Waiting { due, attempt } if attempt > 0 && self.downloads != self.checked => {
                self.checked = self.downloads;
                if limits.size.is_some() {
                    self.stage = Stage::Waiting {
                        due: due.min(self.after_download(now)),
                        attempt,
                    };
                }
                None
            }
            Stage::Scanned {
                total,
                kept,
                attempt,
            } => {
                self.partial_counted = partial;
                let total = total.saturating_sub(partial).max(0);
                let under = limits.size.is_none_or(|limit| total <= limit);
                if limits.none() || (under && limits.keep.is_none()) {
                    self.finish();
                    return None;
                }
                // Under the limit only the age rule applies: `kept` can hold
                // partial secret chat files, which `total` leaves out.
                let size = match limits.size {
                    Some(limit) if !under => {
                        if kept < limit {
                            self.kept_files = KeptFiles::Fit;
                        } else if self.kept_files == KeptFiles::Emptied {
                            self.floor = total;
                            self.stage = Stage::Idle;
                            return None;
                        } else {
                            self.kept_files = KeptFiles::Emptying;
                        }
                        limit.saturating_sub(kept).max(0)
                    }
                    _ => {
                        self.kept_files = KeptFiles::Fit;
                        ANY_SIZE
                    }
                };
                let file_types: Vec<_> = REMOVABLE
                    .iter()
                    .filter(|(_, folder)| !held.contains(folder))
                    .map(|(kind, _)| *kind)
                    .collect();
                // TDLib reads an empty list as "its default types".
                if file_types.is_empty() {
                    self.leftover(now, attempt, total);
                    return None;
                }
                self.partial_at_removal = partial;
                Some(Ask::Remove {
                    size,
                    ttl: i32::try_from(limits.keep.unwrap_or(KEEP_FOREVER_SECS))
                        .unwrap_or(i32::MAX),
                    count: i32::try_from(UNLIMITED_FILE_COUNT).unwrap_or(i32::MAX),
                    file_types,
                })
            }
            Stage::Removed { .. } => Some(Ask::Verify),
            Stage::Verified {
                total,
                left,
                attempt,
            } => {
                self.partial_counted = partial;
                let total = total.saturating_sub(partial).max(0);
                let left = left.saturating_sub(self.partial_at_removal).max(0);
                let over = limits.size.is_some_and(|limit| total > limit);
                if self.kept_files == KeptFiles::Emptying {
                    self.kept_files = KeptFiles::Emptied;
                    self.floor = total;
                    self.stage = Stage::Idle;
                } else if over || total > left {
                    let floor = if over { total } else { 0 };
                    self.leftover(now, attempt, floor);
                } else {
                    self.finish();
                }
                None
            }
            Stage::Failed { attempt } => {
                self.leftover(now, attempt, self.floor);
                None
            }
            Stage::Watching { .. }
            | Stage::Waiting { .. }
            | Stage::Checking { .. }
            | Stage::Scanning { .. }
            | Stage::Removing { .. }
            | Stage::Verifying { .. } => None,
        }
    }

    /// `at`, or later: downloads lead to a cleanup only so often.
    fn spaced(&self, at: Instant) -> Instant {
        self.last_run
            .map_or(at, |last| after(last, DOWNLOAD_GAP).max(at))
    }

    fn after_download(&self, now: Instant) -> Instant {
        self.spaced(after(now, DOWNLOAD_DELAY))
    }

    fn relimit(&mut self, now: Instant, limits: Limits) {
        let first = self.acted_on.replace(limits).is_none();
        self.floor = 0;
        self.kept_files = KeptFiles::Fit;
        self.stage = match limits.none() {
            true => Stage::Idle,
            false => Stage::Waiting {
                due: after(now, if first { START_DELAY } else { CHANGE_DELAY }),
                attempt: 0,
            },
        };
    }

    fn finish(&mut self) {
        self.floor = 0;
        self.kept_files = KeptFiles::Fit;
        self.stage = Stage::Idle;
    }

    fn leftover(&mut self, now: Instant, attempt: u8, floor: i64) {
        self.floor = floor;
        self.stage = match RETRIES.get(usize::from(attempt)) {
            Some(wait) => Stage::Waiting {
                due: after(now, *wait),
                attempt: attempt.saturating_add(1),
            },
            None => Stage::Idle,
        };
    }

    /// `ask` went out as `request`.
    pub fn sent(&mut self, now: Instant, ask: &Ask, request: RequestId) {
        self.stage = match (ask, self.stage) {
            (Ask::Fast, _) => Stage::Checking { request },
            (Ask::Scan, Stage::Waiting { attempt, .. }) => {
                self.last_run = Some(now);
                self.checked = self.downloads;
                Stage::Scanning { request, attempt }
            }
            (Ask::Remove { .. }, Stage::Scanned { attempt, .. }) => {
                Stage::Removing { request, attempt }
            }
            (Ask::Verify, Stage::Removed { left, attempt, .. }) => Stage::Verifying {
                request,
                left,
                attempt,
            },
            (_, stage) => stage,
        };
    }

    /// `ask` did not go out.
    pub fn send_failed(&mut self, ask: &Ask) {
        self.stage = match (ask, self.stage) {
            (Ask::Fast, _) => Stage::Idle,
            (
                _,
                Stage::Waiting { attempt, .. }
                | Stage::Scanned { attempt, .. }
                | Stage::Removed { attempt, .. },
            ) => Stage::Failed { attempt },
            (_, stage) => stage,
        };
    }

    /// A `storageStatistics` answer to `asked`.
    pub fn statistics(
        &mut self,
        asked: RequestId,
        total: i64,
        by_file_type: &[StorageFileTypeStats],
    ) {
        if self.request() != Some(asked) {
            return;
        }
        self.stage = match self.stage {
            Stage::Scanning { attempt, .. } => Stage::Scanned {
                total,
                kept: by_file_type
                    .iter()
                    .filter(|entry| {
                        entry.file_type != PARTIAL
                            && REMOVABLE
                                .iter()
                                .all(|(kind, _)| *kind != entry.file_type.as_str())
                    })
                    .fold(0, |sum, entry| sum.saturating_add(entry.size)),
                attempt,
            },
            Stage::Removing { request, attempt } => Stage::Removed {
                request,
                left: total,
                attempt,
            },
            Stage::Verifying { left, attempt, .. } => Stage::Verified {
                total,
                left,
                attempt,
            },
            stage => stage,
        };
    }

    /// A `storageStatisticsFast` answer to `asked`.
    pub fn fast_statistics(&mut self, asked: RequestId, files_size: i64) {
        if self.stage == (Stage::Checking { request: asked }) {
            self.stage = Stage::Checked { files_size };
        }
    }

    /// `asked` ended in an error: another storage request cancels a running
    /// one, and a closing client fails them all.
    pub fn failed(&mut self, asked: RequestId) {
        if self.request() != Some(asked) {
            return;
        }
        self.stage = match self.stage {
            Stage::Scanning { attempt, .. }
            | Stage::Removing { attempt, .. }
            | Stage::Verifying { attempt, .. } => Stage::Failed { attempt },
            _ => Stage::Idle,
        };
    }
}

/// The TDLib cache folder `path` is in, under any of the cache `roots`: the
/// first folder below `files_directory`, or a media folder of the database
/// directory itself. `None` for a file outside the cache.
pub fn cache_folder(path: &Path, roots: &[PathBuf]) -> Option<&'static str> {
    roots.iter().find_map(|root| {
        let below = path.strip_prefix(root).ok()?;
        let name = match below.components().next()? {
            Component::Normal(first) if below.components().count() > 1 => first,
            _ => root.file_name()?,
        };
        REMOVABLE
            .iter()
            .map(|(_, folder)| *folder)
            .find(|folder| name == *folder)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A paused secret chat download carries `fileTypeSecret`, so it shows
    /// among the kept files though the total leaves it out.
    #[test]
    fn under_the_limit_only_the_age_rule_applies() {
        const MIB: i64 = 1 << 20;
        let limits = Limits {
            size: Some(1024 * MIB),
            keep: Some(31 * 86_400),
        };
        let start = Instant::now();
        let mut cleaner = Cleaner::default();
        assert_eq!(cleaner.advance(start, limits, &[], 0), None);
        let now = after(start, START_DELAY);
        let ask = cleaner.advance(now, limits, &[], 0).expect("a scan");
        cleaner.sent(now, &ask, RequestId(1));
        let entry = |kind: &str, size| StorageFileTypeStats {
            file_type: kind.to_owned(),
            size,
            count: 1,
        };
        cleaner.statistics(
            RequestId(1),
            1500 * MIB,
            &[
                entry("fileTypeVideo", 300 * MIB),
                entry("fileTypeSecret", 1200 * MIB),
            ],
        );
        let ask = cleaner.advance(now, limits, &[], 1200 * MIB);
        let Some(Ask::Remove { size, ttl, .. }) = ask else {
            panic!("the age rule still runs: {ask:?}");
        };
        assert_eq!((size, ttl), (ANY_SIZE, 31 * 86_400));
    }

    #[test]
    fn a_path_belongs_to_the_cache_folder_it_is_in() {
        let roots = [PathBuf::from("/a/files"), PathBuf::from("/a/db/stickers")];
        let folder = |path: &str| cache_folder(Path::new(path), &roots);
        assert_eq!(folder("/a/files/videos/x.mp4"), Some("videos"));
        assert_eq!(folder("/a/files/temp/x"), None);
        assert_eq!(folder("/a/db/stickers/x.webp"), Some("stickers"));
        assert_eq!(folder("/a/files/loose"), None);
        assert_eq!(folder("/home/videos/x.mp4"), None);
    }
}
