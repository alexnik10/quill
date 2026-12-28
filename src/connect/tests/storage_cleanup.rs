//! Issue #1736: the local storage limits are enforced when they are
//! exceeded, not once a day. Time is the `Instant` handed to `poll_ticks`.
use super::super::{ConnectDriver, RecordingSender, TickScope};
use super::*;
use crate::clock::{Duration, Instant};
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::net_watch::NetworkState;
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const GIB: i64 = 1 << 30;
const MIB: i64 = 1 << 20;
const MINUTE: u64 = 60;

struct Account {
    dir: PathBuf,
    driver: ConnectDriver<Arc<RecordingSender>>,
    sent: Arc<RecordingSender>,
    sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    start: Instant,
}

impl Drop for Account {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Account {
    /// A Ready account that has not reported any storage option yet.
    fn ready() -> Self {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let sent = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&sent, prepared, &sink, &seq);
        sent.sent.lock().expect("sent").clear();
        Self {
            dir,
            driver,
            sent,
            sink,
            seq,
            start: Instant::now(),
        }
    }

    fn feed(&mut self, value: Value) {
        let owned = copy_and_parse(&value.to_string(), &self.seq, &self.sink).expect("parses");
        self.driver.ingest(owned).expect("ingests");
    }

    /// TDLib holding `size` bytes and `keep` seconds (`None`: no limit), as
    /// its `updateOption`s say it.
    fn limits(&mut self, size: Option<i64>, keep: Option<i64>) {
        for (name, value) in crate::storage_limits::options_for(size, keep) {
            let value = match value {
                crate::storage_limits::StorageOptionValue::Boolean(on) => {
                    json!({"@type": "optionValueBoolean", "value": on})
                }
                crate::storage_limits::StorageOptionValue::Integer(n) => {
                    json!({"@type": "optionValueInteger", "value": n.to_string()})
                }
            };
            self.feed(json!({"@type": "updateOption", "name": name, "value": value}));
        }
    }

    fn tick(&mut self, at_secs: u64) {
        self.driver.poll_ticks(
            TickScope::Background,
            self.start + Duration::from_secs(at_secs),
            NetworkState {
                epoch: 0,
                available: true,
            },
        );
    }

    /// The storage requests sent since the last call.
    fn storage_requests(&mut self) -> Vec<Value> {
        std::mem::take(&mut *self.sent.sent.lock().expect("sent"))
            .iter()
            .filter_map(|json| serde_json::from_str::<Value>(json).ok())
            .filter(|request| {
                request["@type"]
                    .as_str()
                    .is_some_and(|kind| kind.contains("Storage"))
            })
            .collect()
    }

    /// The one storage request sent since the last call.
    fn request(&mut self, kind: &str) -> Value {
        let mut sent = self.storage_requests();
        assert_eq!(sent.len(), 1, "one {kind}: {sent:?}");
        let request = sent.remove(0);
        assert_eq!(request["@type"], kind, "{request}");
        request
    }

    fn answer_stats(&mut self, request: &Value, by_type: &[(&str, i64)]) {
        let total: i64 = by_type.iter().map(|(_, size)| size).sum();
        let entries: Vec<Value> = by_type
            .iter()
            .map(|(kind, size)| {
                json!({"@type": "storageStatisticsByFileType",
                       "file_type": {"@type": kind}, "size": size, "count": 1})
            })
            .collect();
        self.feed(json!({
            "@type": "storageStatistics", "@extra": request["@extra"], "size": total,
            "count": 1,
            "by_chat": [{"@type": "storageStatisticsByChat", "chat_id": 0, "size": total,
                         "count": 1, "by_file_type": entries}],
        }));
    }

    fn page_total(&self) -> Option<i64> {
        let stats = self.driver.session.settings.storage_stats.data();
        stats.map(|stats| stats.total_size)
    }
}

/// `request` without its `@extra`, to compare the whole payload.
fn payload(mut request: Value) -> Value {
    if let Some(object) = request.as_object_mut() {
        object.remove("@extra");
    }
    request
}

fn statistics_request() -> Value {
    json!({"@type": "getStorageStatistics", "chat_limit": 50})
}

fn cleanup_request(size: i64, ttl: i64) -> Value {
    let types: Vec<Value> = [
        "fileTypeThumbnail",
        "fileTypeProfilePhoto",
        "fileTypePhoto",
        "fileTypePhotoStory",
        "fileTypeVoiceNote",
        "fileTypeVideo",
        "fileTypeVideoStory",
        "fileTypeDocument",
        "fileTypeSticker",
        "fileTypeAudio",
        "fileTypeAnimation",
        "fileTypeVideoNote",
        "fileTypeSecure",
        "fileTypeLivePhotoVideo",
    ]
    .iter()
    .map(|kind| json!({"@type": kind}))
    .collect();
    json!({
        "@type": "optimizeStorage", "size": size, "ttl": ttl, "count": 2_000_000_000_i64,
        "immunity_delay": 300, "file_types": types, "chat_ids": [], "exclude_chat_ids": [],
        "return_deleted_file_statistics": false, "chat_limit": 50,
    })
}

/// Start to finish: scan, clean, check. Returns after the check's answer.
fn clean(account: &mut Account, at: u64, before: &[(&str, i64)], after: &[(&str, i64)]) {
    account.tick(at);
    account.tick(at + 10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, before);
    account.tick(at + 10);
    let remove = account.request("optimizeStorage");
    account.answer_stats(&remove, after);
    account.tick(at + 10);
    let check = account.request("getStorageStatistics");
    account.answer_stats(&check, after);
    account.tick(at + 10);
}

#[test]
fn usage_over_the_limit_is_cleaned_up_at_once_and_the_page_shows_it() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    assert_eq!(payload(scan.clone()), statistics_request());
    // 100 MiB of secret-chat files may not be fetched again: they stay, and
    // the rest must fit in what they leave.
    account.answer_stats(
        &scan,
        &[("fileTypeVideo", 2 * GIB), ("fileTypeSecret", 100 * MIB)],
    );
    account.tick(10);
    let remove = account.request("optimizeStorage");
    assert_eq!(
        payload(remove.clone()),
        cleanup_request(GIB - 100 * MIB, 2_000_000_000)
    );
    let after = [("fileTypeVideo", 900 * MIB), ("fileTypeSecret", 100 * MIB)];
    account.answer_stats(&remove, &after);
    account.tick(10);
    let check = account.request("getStorageStatistics");
    account.answer_stats(&check, &after);
    account.tick(10);
    assert_eq!(account.storage_requests(), Vec::<Value>::new());
    let settings = &account.driver.session.settings;
    assert!(settings.storage_clear.freed().is_none(), "no toast");
    assert!(!settings.storage_clear.is_clearing());
}

#[test]
fn an_open_usage_page_follows_the_cleanup() {
    let mut account = Account::ready();
    account
        .driver
        .maybe_fetch_storage_statistics()
        .expect("ask");
    let page = account.request("getStorageStatistics");
    account.answer_stats(&page, &[("fileTypeVideo", 2 * GIB)]);
    assert_eq!(account.page_total(), Some(2 * GIB));
    account.limits(Some(GIB), None);
    clean(
        &mut account,
        0,
        &[("fileTypeVideo", 2 * GIB)],
        &[("fileTypeVideo", GIB)],
    );
    assert_eq!(account.page_total(), Some(GIB));
}

#[test]
fn lowering_either_limit_cleans_up_again() {
    let mut account = Account::ready();
    account.limits(Some(5 * GIB), None);
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", 2 * GIB)]);
    account.tick(10);
    assert_eq!(account.storage_requests(), Vec::<Value>::new(), "under");
    account.limits(Some(GIB), None);
    clean(
        &mut account,
        20,
        &[("fileTypeVideo", 2 * GIB)],
        &[("fileTypeVideo", GIB)],
    );
    // "Clear files older than": nothing to see in the totals, so it runs.
    account.limits(Some(GIB), Some(7 * 86_400));
    account.tick(100);
    account.tick(110);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", GIB)]);
    account.tick(110);
    let remove = account.request("optimizeStorage");
    assert_eq!(payload(remove), cleanup_request(1 << 52, 7 * 86_400));
}

#[test]
fn no_limits_means_no_cleanup() {
    let mut account = Account::ready();
    account.limits(None, None);
    for at in [0, 10, 100 * MINUTE] {
        account.tick(at);
    }
    assert_eq!(account.storage_requests(), Vec::<Value>::new());
}

#[test]
fn each_account_follows_its_own_limits() {
    let mut limited = Account::ready();
    let mut free = Account::ready();
    limited.limits(Some(GIB), None);
    free.limits(None, None);
    for at in [0, 10] {
        limited.tick(at);
        free.tick(at);
    }
    limited.request("getStorageStatistics");
    assert_eq!(free.storage_requests(), Vec::<Value>::new());
}

#[test]
fn a_signed_out_account_is_not_cleaned_up() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.feed(json!({"@type": "updateAuthorizationState",
        "authorization_state": {"@type": "authorizationStateLoggingOut"}}));
    account.feed(
        json!({"@type": "error", "code": 500, "message": "Request aborted",
        "@extra": scan["@extra"]}),
    );
    for at in [20, 100 * MINUTE] {
        account.tick(at);
    }
    assert_eq!(account.storage_requests(), Vec::<Value>::new());
}

#[test]
fn downloads_over_the_limit_lead_to_one_spaced_cleanup() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", GIB / 2)]);
    account.tick(10);
    for file in 1..4 {
        account.feed(downloaded(file));
    }
    account.tick(20);
    assert_eq!(account.storage_requests(), Vec::<Value>::new(), "not yet");
    account.tick(60);
    let fast = account.request("getStorageStatisticsFast");
    assert_eq!(
        payload(fast.clone()),
        json!({"@type": "getStorageStatisticsFast"})
    );
    account.feed(
        json!({"@type": "storageStatisticsFast", "@extra": fast["@extra"],
        "files_size": 2 * GIB, "file_count": 3, "database_size": 0,
        "language_pack_database_size": 0, "log_size": 0}),
    );
    // The last full run was at 10 s: the next waits five minutes from it.
    account.tick(61);
    assert_eq!(account.storage_requests(), Vec::<Value>::new(), "spaced");
    account.tick(10 + 5 * MINUTE);
    account.request("getStorageStatistics");
    account.tick(10 + 5 * MINUTE);
    assert_eq!(
        account.storage_requests(),
        Vec::<Value>::new(),
        "one at a time"
    );
}

#[test]
fn what_could_not_be_deleted_is_tried_again_a_few_times_only() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    let stuck = [("fileTypeVideo", 2 * GIB)];
    let mut at = 0;
    for round in 0..4 {
        account.tick(at);
        account.tick(at + 10);
        let scan = account.request("getStorageStatistics");
        account.answer_stats(&scan, &stuck);
        account.tick(at + 10);
        let remove = account.request("optimizeStorage");
        // TDLib counts a file whose unlink failed as gone.
        account.answer_stats(&remove, &[("fileTypeVideo", GIB)]);
        account.tick(at + 10);
        let check = account.request("getStorageStatistics");
        account.answer_stats(&check, &stuck);
        account.tick(at + 10);
        assert_eq!(account.storage_requests(), Vec::<Value>::new(), "{round}");
        at += 3 * 60 * MINUTE;
    }
    account.tick(at);
    account.tick(at + 10);
    assert_eq!(account.storage_requests(), Vec::<Value>::new(), "given up");
}

#[test]
fn a_download_does_not_sit_out_a_long_retry_wait() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    let stuck = [("fileTypeVideo", 2 * GIB)];
    // Two runs that leave usage over: the next retry is 30 minutes off.
    let mut at = 0;
    for _ in 0..2 {
        clean(&mut account, at, &stuck, &stuck);
        at += 7 * MINUTE;
    }
    account.feed(downloaded(1));
    account.tick(at);
    account.tick(at + 5 * MINUTE);
    account.request("getStorageStatistics");
}

#[test]
fn a_cleanup_waits_for_the_users_clear_cache() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    account.driver.clear_storage(&[], &[]).expect("clear");
    let clear = account.request("optimizeStorage");
    account.tick(0);
    account.tick(10);
    assert_eq!(account.storage_requests(), Vec::<Value>::new());
    account.answer_stats(&clear, &[("fileTypeVideo", 100)]);
    assert_eq!(
        account.driver.session.settings.storage_clear.freed(),
        Some(100)
    );
    account.storage_requests();
    account.tick(20);
    // The page's own refetch after a clear comes first; nothing is sent
    // while it is out.
    assert_eq!(account.storage_requests(), Vec::<Value>::new());
}

fn downloaded(id: i32) -> Value {
    json!({"@type": "updateFile", "file": {"@type": "file", "id": id, "size": 10,
        "expected_size": 10,
        "local": {"@type": "localFile", "path": format!("/quill-test/videos/{id}"),
                  "can_be_downloaded": true, "can_be_deleted": true,
                  "is_downloading_active": false, "is_downloading_completed": true,
                  "download_offset": 0, "downloaded_prefix_size": 10, "downloaded_size": 10},
        "remote": {"@type": "remoteFile", "id": "r", "unique_id": "u",
                   "is_uploading_active": false, "is_uploading_completed": true,
                   "uploaded_size": 10}}})
}

/// TDLib takes at most `i32::MAX` KiB (`OptionManager::set_option`).
#[test]
fn no_size_limit_is_a_value_tdlib_takes_and_reads_back_as_no_limit() {
    let mut account = Account::ready();
    account
        .driver
        .set_storage_limits(None, Some(7 * 86_400))
        .expect("send");
    let sent = account.sent.snapshot();
    let size: Value = serde_json::from_str(sent.first().expect("sent")).expect("json");
    assert_eq!(size["name"], "storage_max_files_size");
    assert_eq!(
        size["value"],
        json!({"@type": "optionValueInteger", "value": "2147483647"})
    );
    account.limits(None, Some(7 * 86_400));
    let limits = account.driver.session.settings.storage_limits;
    assert!(limits.chosen());
    assert_eq!(limits.size_limit(), None);
    assert_eq!(limits.keep_for(), Some(7 * 86_400));
}

/// The `file_types` of the removal that follows a scan over the limit.
fn removed_types(account: &mut Account) -> Vec<String> {
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", 2 * GIB)]);
    assert!(account.driver.storage_cleanup_wants_files());
    account.tick(10);
    let remove = account.request("optimizeStorage");
    remove["file_types"]
        .as_array()
        .expect("types")
        .iter()
        .filter_map(|kind| kind["@type"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn folders_of_files_in_use_are_left_alone() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    let files = account.driver.tdlib_files().to_path_buf();
    let stickers = account
        .driver
        .tdlib_media_roots()
        .into_iter()
        .find(|root| root.ends_with("stickers"))
        .expect("stickers root");
    account.driver.set_files_in_use(vec![
        files.join("music").join("playing.mp3"),
        files.join("photos").join("shown.jpg"),
        stickers.join("shown.webm"),
        PathBuf::from("/quill-test/Downloads/videos/saved.mp4"),
    ]);
    let types = removed_types(&mut account);
    for held in [
        "fileTypeAudio",
        "fileTypePhoto",
        "fileTypeLivePhotoVideo",
        "fileTypeSticker",
    ] {
        assert!(!types.iter().any(|t| t == held), "{held}: {types:?}");
    }
    // The saved file is outside the cache: videos are not held for it.
    assert!(types.iter().any(|t| t == "fileTypeVideo"), "{types:?}");
}

#[test]
fn a_file_being_sent_and_a_running_download_are_left_alone() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    let sending = account.driver.tdlib_files().join("documents").join("a.pdf");
    let mut upload = downloaded(1);
    upload["file"]["local"]["path"] = json!(sending.to_string_lossy());
    upload["file"]["remote"]["is_uploading_active"] = json!(true);
    upload["file"]["remote"]["is_uploading_completed"] = json!(false);
    account.feed(upload);
    let mut running = downloaded(2);
    running["file"]["local"]["is_downloading_active"] = json!(true);
    running["file"]["local"]["is_downloading_completed"] = json!(false);
    account.feed(running);
    let types = removed_types(&mut account);
    assert!(!types.iter().any(|t| t == "fileTypeDocument"), "{types:?}");
    assert!(types.iter().any(|t| t == "fileTypeVideo"), "{types:?}");
}

/// A partial download's bytes as TDLib counts them: written, not sparse.
fn partial(account: &Account, name: &str, len: usize) -> PathBuf {
    let dir = account.driver.tdlib_files().join("temp");
    std::fs::create_dir_all(&dir).expect("temp");
    let path = dir.join(name);
    let file = std::fs::File::create(&path).expect("partial");
    std::io::Write::write_all(&mut &file, &vec![1; len]).expect("write");
    file.set_modified(long_ago()).expect("mtime");
    file.sync_all().expect("sync");
    path
}

fn long_ago() -> std::time::SystemTime {
    std::time::UNIX_EPOCH + Duration::from_secs(1_000_000)
}

fn modified(path: &std::path::Path) -> std::time::SystemTime {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .expect("mtime")
}

/// TDLib keeps a paused download's file under its final type, so no list of
/// types protects it: only its age does.
#[test]
fn a_paused_download_outlives_a_cleanup() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    // One the session has heard of, and one left by an earlier run of Quill.
    let known = partial(&account, "known", 10);
    let unknown = partial(&account, "unknown", 10);
    let mut paused = downloaded(1);
    paused["file"]["local"]["path"] = json!(known.to_string_lossy());
    paused["file"]["local"]["is_downloading_completed"] = json!(false);
    account.feed(paused);
    let types = removed_types(&mut account);
    assert!(!types.iter().any(|t| t == "fileTypeUnknown"), "{types:?}");
    let fresh = std::time::SystemTime::now() - Duration::from_secs(60);
    for path in [&known, &unknown] {
        assert!(modified(path) > fresh, "young enough for TDLib to keep");
    }
}

#[test]
fn a_partial_download_gets_its_age_back_after_the_removal() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    let path = partial(&account, "paused", 10);
    clean(
        &mut account,
        0,
        &[("fileTypeVideo", 2 * GIB)],
        &[("fileTypeVideo", GIB)],
    );
    assert_eq!(
        modified(&path),
        long_ago(),
        "TDLib's daily cleanup still ages it"
    );
}

#[test]
fn partial_downloads_do_not_count_against_the_limit() {
    let mut account = Account::ready();
    account.limits(Some(10 * MIB), None);
    partial(&account, "large", 8 << 20);
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", 16 * MIB)]);
    account.tick(10);
    assert_eq!(account.storage_requests(), Vec::<Value>::new());
}

#[test]
fn a_download_under_a_time_limit_alone_does_not_spin_the_poll_loop() {
    let mut account = Account::ready();
    account.limits(None, Some(7 * 86_400));
    // A failed delete: TDLib counts it gone, the folders still hold it.
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", GIB)]);
    account.tick(10);
    let remove = account.request("optimizeStorage");
    account.answer_stats(&remove, &[]);
    account.tick(10);
    let check = account.request("getStorageStatistics");
    account.answer_stats(&check, &[("fileTypeVideo", GIB)]);
    account.tick(10);
    account.feed(downloaded(1));
    account.tick(20);
    let now = account.start + Duration::from_secs(20);
    let wait = account.driver.storage_cleanup_deadline(now);
    assert!(wait.is_none_or(|wait| wait > Duration::ZERO), "{wait:?}");
}

#[test]
fn files_that_are_kept_filling_the_limit_empty_the_rest_once() {
    let mut account = Account::ready();
    account.limits(Some(GIB), None);
    let before = [("fileTypeSecret", 2 * GIB), ("fileTypeVideo", GIB)];
    let after = [("fileTypeSecret", 2 * GIB)];
    clean(&mut account, 0, &before, &after);
    for at in [7 * MINUTE, 40 * MINUTE, 200 * MINUTE] {
        account.tick(at);
    }
    assert_eq!(account.storage_requests(), Vec::<Value>::new(), "no retry");
    // A download later leads to a look, and no removal.
    let grown = [("fileTypeSecret", 2 * GIB), ("fileTypeVideo", GIB)];
    let scan = downloads_past_the_limit(&mut account, 300 * MINUTE, 3 * GIB);
    account.answer_stats(&scan, &grown);
    account.tick(300 * MINUTE + 40);
    assert_eq!(account.storage_requests(), Vec::<Value>::new(), "once");
    // The kept files fit again: cleaning resumes.
    let fits = [("fileTypeSecret", MIB), ("fileTypeVideo", 4 * GIB)];
    let scan = downloads_past_the_limit(&mut account, 400 * MINUTE, 4 * GIB);
    account.answer_stats(&scan, &fits);
    account.tick(400 * MINUTE + 40);
    let remove = account.request("optimizeStorage");
    assert_eq!(remove["size"], json!(GIB - MIB));
}

/// A download at `at`, the fast count finding `files_size`, and the scan that
/// follows.
fn downloads_past_the_limit(account: &mut Account, at: u64, files_size: i64) -> Value {
    account.feed(downloaded((at % 100_000) as i32));
    account.tick(at);
    account.tick(at + 30);
    let fast = account.request("getStorageStatisticsFast");
    account.feed(
        json!({"@type": "storageStatisticsFast", "@extra": fast["@extra"],
        "files_size": files_size, "file_count": 3, "database_size": 0,
        "language_pack_database_size": 0, "log_size": 0}),
    );
    // One pass settles the count, the next sends.
    account.tick(at + 30);
    account.tick(at + 30);
    account.request("getStorageStatistics")
}

/// TDLib's running count holds the partial files of its last folder scan,
/// not those begun since.
#[test]
fn a_partial_download_begun_since_the_scan_does_not_hide_an_overflow() {
    let mut account = Account::ready();
    account.limits(Some(10 * MIB), None);
    account.tick(0);
    account.tick(10);
    let scan = account.request("getStorageStatistics");
    account.answer_stats(&scan, &[("fileTypeVideo", MIB)]);
    account.tick(10);
    partial(&account, "begun-later", 8 << 20);
    downloads_past_the_limit(&mut account, 10 * MINUTE, 12 * MIB);
}
