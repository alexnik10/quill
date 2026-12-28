//! Connect driver: the automatic cleanup to the local storage limits. The
//! decisions are [`crate::storage_cleanup`]'s; this sends what it asks for,
//! from the poll ticks of every account.
use super::partial_downloads::{self, PartialShield};
use super::*;
use crate::clock::{Duration, Instant};
use crate::storage_cleanup::{Ask, IMMUNITY_SECS, Limits, Stage, cache_folder};
use crate::telegram::requests::get_storage_statistics_fast;
use std::path::PathBuf;

impl<S: JsonSender> ConnectDriver<S> {
    /// The files a player, a viewer or the composer holds open now. Paths
    /// outside this account's cache are ignored.
    pub fn set_files_in_use(&mut self, paths: Vec<PathBuf>) {
        self.files_in_use = paths;
    }

    /// A removal is at hand, so [`Self::set_files_in_use`] is wanted before
    /// the next tick.
    pub fn storage_cleanup_wants_files(&self) -> bool {
        matches!(
            self.session.settings.storage_cleanup.stage(),
            Stage::Scanning { .. } | Stage::Scanned { .. }
        )
    }

    /// Nothing goes out before the account is Ready, or while another
    /// storage request is out: TDLib cancels a running one for the next
    /// (`StorageManager`), the user's "Clear cache" among them.
    fn storage_cleanup_blocked(&self) -> bool {
        let settings = &self.session.settings;
        !self.chats_path_active()
            || settings.storage_clear.is_clearing()
            || settings.storage_stats.request().is_some_and(|request| {
                self.session.requests.purpose(request) == Some(RequestPurpose::GetStorageStatistics)
            })
    }

    pub(crate) fn storage_cleanup_deadline(&self, now: Instant) -> Option<Duration> {
        if self.storage_cleanup_blocked() {
            return None;
        }
        let due = self.session.settings.storage_cleanup.due(now)?;
        Some(due.saturating_duration_since(now))
    }

    /// TDLib's `temp` folders, under both directories it downloads into.
    fn partial_dirs(&self) -> [PathBuf; 2] {
        [
            self.paths.tdlib_files.join("temp"),
            self.paths.tdlib_database.join("temp"),
        ]
    }

    pub(crate) fn storage_cleanup_tick(&mut self, now: Instant) -> bool {
        // The removal is over, however it ended.
        if !matches!(
            self.session.settings.storage_cleanup.stage(),
            Stage::Removing { .. }
        ) {
            self.partial_shield = None;
        }
        if self.storage_cleanup_blocked() {
            return false;
        }
        let options = self.session.settings.storage_limits;
        let limits = Limits {
            size: options.size_limit(),
            keep: options.keep_for(),
        };
        let stage = self.session.settings.storage_cleanup.stage();
        let held = match stage {
            Stage::Scanned { .. } => self.held_folders(),
            _ => Vec::new(),
        };
        let partial = match self.session.settings.storage_cleanup.reads_partial() {
            true => partial_downloads::bytes(&self.partial_dirs()),
            false => 0,
        };
        let cleaner = &mut self.session.settings.storage_cleanup;
        let Some(ask) = cleaner.advance(now, limits, &held, partial) else {
            return false;
        };
        let extra = self.session.request(RequestPurpose::StorageCleanup, None);
        let json = match &ask {
            Ask::Fast => get_storage_statistics_fast(extra),
            Ask::Scan | Ask::Verify => get_storage_statistics(extra, 50),
            Ask::Remove {
                size,
                ttl,
                count,
                file_types,
            } => optimize_storage(
                extra,
                &OptimizeStorage {
                    size: *size,
                    ttl: *ttl,
                    count: *count,
                    immunity_delay: IMMUNITY_SECS,
                    file_types,
                    return_deleted_file_statistics: false,
                    ..OptimizeStorage::everything(50)
                },
            ),
        };
        if matches!(ask, Ask::Remove { .. }) {
            self.partial_shield = Some(PartialShield::over(&self.partial_dirs()));
        }
        // A usage page that waits for the previous request of this run
        // waits for this one.
        let stage = self.session.settings.storage_cleanup.stage();
        let page = &mut self.session.settings.storage_stats;
        let followed = matches!(stage, Stage::Removed { request, .. } if page.waits_for(request));
        let sent = self.sender.send_json(&json).is_ok();
        let settings = &mut self.session.settings;
        if sent {
            settings.storage_cleanup.sent(now, &ask, extra);
            if followed {
                settings.storage_stats.begin_with(extra);
            }
        } else {
            self.session.requests.take(extra);
            settings.storage_cleanup.send_failed(&ask);
            if followed {
                settings.storage_stats.fail("Couldn't load storage usage.");
            }
        }
        sent
    }

    /// The cache folders a cleanup must leave alone: those of files in use
    /// and of files being sent.
    fn held_folders(&self) -> Vec<&'static str> {
        let mut roots = self.tdlib_media_roots();
        let canonical: Vec<PathBuf> = roots.iter().filter_map(|r| r.canonicalize().ok()).collect();
        roots.extend(canonical);
        let files = || self.session.media.files.values();
        let sending = files()
            .filter(|file| file.local.uploaded_size().is_some())
            .map(|file| PathBuf::from(file.local.path()));
        self.files_in_use
            .iter()
            .cloned()
            .chain(sending)
            .filter_map(|path| cache_folder(&path, &roots))
            .collect()
    }
}
