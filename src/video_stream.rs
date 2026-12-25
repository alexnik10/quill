//! Progressive video streaming buffer and TDLib range scheduler.
//!
//! Coordinates partial `downloadFile(offset, limit)` requests with a player's
//! byte-range reads (`AVIOContext` on Linux/Windows/macOS-ffmpeg and
//! `AVAssetResourceLoaderDelegate` on macOS AVPlayer).
//!
//! - [`ByteRangeSet`] tracks sorted, merged byte ranges verified on disk via
//!   TDLib `updateFile` (`download_offset` + `downloaded_prefix_size`).
//! - [`StreamBuffer`] is shared between the UI/TDLib session and the player
//!   backend: reads return immediately when bytes are local, or request the
//!   needed offset and wake when `updateFile` delivers them.
//! - [`StreamStatus`] is an explicit enum state machine (no stage booleans).

use crate::ids::FileId;
use crate::locks::lock_or_recover;
use crate::telegram::envelope::ParsedFile;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// Read-ahead window: when the contiguous downloaded prefix ahead of the
/// current read cursor drops below this threshold, request the next missing
/// byte range from TDLib.
pub const READ_AHEAD_LOW_WATER: u64 = 1024 * 1024;

/// Sorted, non-overlapping, merged byte ranges `[start, end)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByteRangeSet {
    ranges: Vec<Range<u64>>,
}

impl ByteRangeSet {
    /// Insert `[start, start + len)` and merge overlapping or adjacent ranges.
    pub fn insert(&mut self, start: u64, len: u64) {
        if len == 0 {
            return;
        }
        let end = start.saturating_add(len);
        if end <= start {
            return;
        }
        let mut new_start = start;
        let mut new_end = end;
        let mut merged = Vec::with_capacity(self.ranges.len() + 1);
        let mut inserted = false;
        for range in &self.ranges {
            if range.end < new_start {
                merged.push(range.clone());
            } else if new_end < range.start {
                if !inserted {
                    merged.push(new_start..new_end);
                    inserted = true;
                }
                merged.push(range.clone());
            } else {
                new_start = new_start.min(range.start);
                new_end = new_end.max(range.end);
            }
        }
        if !inserted {
            merged.push(new_start..new_end);
        }
        self.ranges = merged;
    }

    pub fn clear(&mut self) {
        self.ranges.clear();
    }

    pub fn ranges(&self) -> &[Range<u64>] {
        &self.ranges
    }

    /// Number of contiguous bytes available starting at `offset`.
    pub fn contiguous_available_from(&self, offset: u64) -> u64 {
        for range in &self.ranges {
            if offset >= range.start && offset < range.end {
                return range.end.saturating_sub(offset);
            }
            if range.start > offset {
                break;
            }
        }
        0
    }

    /// First byte offset `>= offset` and `< total_size` that is not yet in
    /// the set, or `None` if `[offset, total_size)` is completely available.
    pub fn next_missing_from(&self, offset: u64, total_size: u64) -> Option<u64> {
        if offset >= total_size {
            return None;
        }
        let mut cursor = offset;
        for range in &self.ranges {
            if range.end <= cursor {
                continue;
            }
            if range.start > cursor {
                return Some(cursor);
            }
            cursor = range.end;
            if cursor >= total_size {
                return None;
            }
        }
        Some(cursor)
    }

    /// Total bytes covered across all ranges.
    pub fn total_bytes(&self) -> u64 {
        self.ranges.iter().fold(0u64, |acc, r| {
            acc.saturating_add(r.end.saturating_sub(r.start))
        })
    }

    /// Map byte ranges proportionally to seconds `[0.0, duration]` for scrubber
    /// display.
    pub fn as_time_ranges(&self, duration: f64, total_size: u64) -> Vec<Range<f64>> {
        if total_size == 0 || !duration.is_finite() || duration <= 0.0 {
            return Vec::new();
        }
        let total_f = total_size as f64;
        self.ranges
            .iter()
            .filter_map(|r| {
                let start = ((r.start as f64 / total_f) * duration).clamp(0.0, duration);
                let end = ((r.end as f64 / total_f) * duration).clamp(0.0, duration);
                (end > start).then_some(start..end)
            })
            .collect()
    }
}

/// Lifecycle stage of a [`StreamBuffer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamStatus {
    /// Streaming partial ranges on demand.
    Active,
    /// Full file is on disk.
    Completed { path: PathBuf },
    /// Stream failed with an error.
    Failed { reason: String },
    /// Stream was canceled by the viewer or player.
    Canceled,
}

/// Error returned when a stream read cannot proceed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamReadError {
    Canceled,
    Failed(String),
    Io(String),
}

/// Non-blocking read outcome for asynchronous consumers (`AVAssetResourceLoader`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamReadOutcome {
    Data(Vec<u8>),
    Eof,
    Pending,
    Err(StreamReadError),
}

/// Pure local-only read outcome for passive consumers (such as hover seek
/// preview thumbnails) that must never trigger TDLib downloads or block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalStreamRead {
    /// `n` bytes were copied into the caller's buffer from local disk.
    Data(usize),
    /// Requested offset is at or past `total_size` (or buffer was empty).
    Eof,
    /// Bytes at the requested offset are not yet downloaded locally.
    Unbuffered,
    /// Stream was canceled, failed, or local I/O errored.
    Closed,
}

type NeedDataWake = Box<dyn Fn(u64) + Send + Sync>;
type DataAvailableWake = Box<dyn Fn() + Send + Sync>;
type NeedWake = (Arc<NeedDataWake>, u64);
type ReadyRead = (PathBuf, usize, Option<NeedWake>);

/// Maximum consecutive times TDLib may stop an active stream download
/// without delivering bytes at the requested offset before failing the stream.
const MAX_STALL_RETRIES: u8 = 2;

struct Inner {
    status: StreamStatus,
    local_path: Option<PathBuf>,
    downloaded: ByteRangeSet,
    /// Offset of the last TDLib `downloadFile` request we issued (or `None`
    /// when idle).
    active_download_offset: Option<u64>,
    /// Last offset requested by a reader miss/read-ahead so we don't spam
    /// duplicate wakes for the same offset.
    last_woken_offset: Option<u64>,
    /// Consecutive `updateFile`s where `!is_downloading_active()` arrived
    /// without delivering bytes at `active_download_offset`.
    stall_count: u8,
    need_data_wake: Option<Arc<NeedDataWake>>,
    data_available_wake: Option<Arc<DataAvailableWake>>,
}

/// Thread-safe progressive stream buffer for a single TDLib video file.
pub struct StreamBuffer {
    file_id: FileId,
    total_size: u64,
    mime_type: String,
    inner: Mutex<Inner>,
    cvar: Condvar,
}

impl StreamBuffer {
    pub fn new(file_id: FileId, total_size: u64, mime_type: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            file_id,
            total_size,
            mime_type: mime_type.into(),
            inner: Mutex::new(Inner {
                status: StreamStatus::Active,
                local_path: None,
                downloaded: ByteRangeSet::default(),
                active_download_offset: None,
                last_woken_offset: None,
                stall_count: 0,
                need_data_wake: None,
                data_available_wake: None,
            }),
            cvar: Condvar::new(),
        })
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn total_size(&self) -> u64 {
        self.total_size
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    /// Register a callback invoked (outside the lock) whenever the stream
    /// needs TDLib to download starting at a byte offset.
    pub fn set_need_data_wake(&self, wake: NeedDataWake) {
        let mut inner = lock_or_recover(&self.inner);
        inner.need_data_wake = Some(Arc::new(wake));
    }

    /// Register a callback invoked (outside the lock) whenever new bytes
    /// arrive or the stream finishes/fails/cancels.
    pub fn set_data_available_wake(&self, wake: DataAvailableWake) {
        let mut inner = lock_or_recover(&self.inner);
        inner.data_available_wake = Some(Arc::new(wake));
    }

    /// Seed or update the buffer from a TDLib `ParsedFile` (`updateFile` or
    /// initial `Session` file entry).
    pub fn on_file_update(&self, file: &ParsedFile) {
        if file.id != self.file_id {
            return;
        }
        let available_wake = {
            let mut inner = lock_or_recover(&self.inner);
            if matches!(
                inner.status,
                StreamStatus::Canceled | StreamStatus::Failed { .. }
            ) {
                return;
            }
            let path_str = file.local.path();
            if !path_str.is_empty() {
                inner.local_path = Some(PathBuf::from(path_str));
            }
            if file.local.is_downloading_completed() && !path_str.is_empty() {
                inner.downloaded.insert(0, self.total_size);
                inner.status = StreamStatus::Completed {
                    path: PathBuf::from(path_str),
                };
                inner.active_download_offset = None;
                inner.last_woken_offset = None;
            } else {
                let prev_bytes = inner.downloaded.total_bytes();
                let offset = u64::try_from(file.local.download_offset()).unwrap_or(0);
                let prefix = u64::try_from(file.local.downloaded_prefix_size()).unwrap_or(0);
                if prefix > 0 {
                    inner.downloaded.insert(offset, prefix);
                    if inner.downloaded.total_bytes() > prev_bytes {
                        inner.stall_count = 0;
                    }
                    // Clear last_woken_offset if the woken offset is now satisfied.
                    if let Some(woken) = inner.last_woken_offset
                        && inner.downloaded.contiguous_available_from(woken) > 0
                    {
                        inner.last_woken_offset = None;
                    }
                }
                if !file.local.is_downloading_active() {
                    let active_off = inner.active_download_offset.take();
                    inner.last_woken_offset = None;
                    if !file.local.can_be_downloaded() {
                        inner.status = StreamStatus::Failed {
                            reason: "Video file cannot be downloaded".into(),
                        };
                    } else if let Some(off) = active_off
                        && inner.downloaded.contiguous_available_from(off) == 0
                    {
                        inner.stall_count = inner.stall_count.saturating_add(1);
                        if inner.stall_count >= MAX_STALL_RETRIES {
                            inner.status = StreamStatus::Failed {
                                reason: "Download stopped without progress".into(),
                            };
                        }
                    }
                }
            }
            inner.data_available_wake.clone()
        };
        self.cvar.notify_all();
        if let Some(wake) = available_wake {
            wake();
        }
    }

    /// Mark that TDLib `downloadFile(offset, 0)` was sent.
    pub fn note_download_requested(&self, offset: u64) {
        let mut inner = lock_or_recover(&self.inner);
        if matches!(inner.status, StreamStatus::Active) {
            inner.active_download_offset = Some(offset);
            inner.last_woken_offset = Some(offset);
        }
    }

    /// Whether `QuillApp` should send `downloadFile` at `offset`.
    pub fn should_request_download(&self, offset: u64) -> bool {
        let inner = lock_or_recover(&self.inner);
        if !matches!(inner.status, StreamStatus::Active) || offset >= self.total_size {
            return false;
        }
        if inner.downloaded.contiguous_available_from(offset) > 0 {
            return false;
        }
        inner.active_download_offset != Some(offset)
    }

    pub fn fail(&self, reason: impl Into<String>) {
        let available_wake = {
            let mut inner = lock_or_recover(&self.inner);
            if matches!(inner.status, StreamStatus::Canceled) {
                return;
            }
            inner.status = StreamStatus::Failed {
                reason: reason.into(),
            };
            inner.active_download_offset = None;
            inner.data_available_wake.clone()
        };
        self.cvar.notify_all();
        if let Some(wake) = available_wake {
            wake();
        }
    }

    /// The reason given to [`StreamBuffer::fail`], or the download's own.
    pub fn failure(&self) -> Option<String> {
        match &lock_or_recover(&self.inner).status {
            StreamStatus::Failed { reason } => Some(reason.clone()),
            _ => None,
        }
    }

    pub fn cancel(&self) {
        let available_wake = {
            let mut inner = lock_or_recover(&self.inner);
            inner.status = StreamStatus::Canceled;
            inner.active_download_offset = None;
            inner.data_available_wake.clone()
        };
        self.cvar.notify_all();
        if let Some(wake) = available_wake {
            wake();
        }
    }

    pub fn is_completed(&self) -> bool {
        let inner = lock_or_recover(&self.inner);
        matches!(inner.status, StreamStatus::Completed { .. })
    }

    pub fn is_canceled(&self) -> bool {
        let inner = lock_or_recover(&self.inner);
        matches!(inner.status, StreamStatus::Canceled)
    }

    pub fn local_path(&self) -> Option<PathBuf> {
        let inner = lock_or_recover(&self.inner);
        inner.local_path.clone()
    }

    pub fn downloaded_bytes(&self) -> u64 {
        let inner = lock_or_recover(&self.inner);
        inner.downloaded.total_bytes().min(self.total_size)
    }

    pub fn buffered_time_ranges(&self, duration: f64) -> Vec<Range<f64>> {
        let inner = lock_or_recover(&self.inner);
        match &inner.status {
            StreamStatus::Completed { .. } => {
                if duration.is_finite() && duration > 0.0 {
                    vec![0.0..duration]
                } else {
                    Vec::new()
                }
            }
            _ => inner.downloaded.as_time_ranges(duration, self.total_size),
        }
    }

    /// Whether `secs` falls inside an already-downloaded range of the stream.
    /// Always `true` once completed; returns `false` on canceled/failed streams
    /// or non-finite inputs. Never triggers a download or blocks.
    pub fn is_time_buffered(&self, secs: f64, duration: f64) -> bool {
        if !secs.is_finite() || !duration.is_finite() || duration <= 0.0 {
            return false;
        }
        let target = secs.clamp(0.0, duration);
        let inner = lock_or_recover(&self.inner);
        match &inner.status {
            StreamStatus::Completed { .. } => true,
            StreamStatus::Canceled | StreamStatus::Failed { .. } => false,
            StreamStatus::Active => {
                if inner.local_path.is_none() || self.total_size == 0 {
                    return false;
                }
                let ranges = inner.downloaded.as_time_ranges(duration, self.total_size);
                ranges
                    .iter()
                    .any(|range| target >= range.start && target <= range.end)
            }
        }
    }

    /// Pure non-blocking read of already-downloaded local bytes only.
    ///
    /// Unlike [`Self::try_read`] and [`Self::read_blocking`], this **never**
    /// invokes `need_data_wake`, never mutates download scheduling state, and
    /// never blocks on the condvar — safe for hover seek previews that must
    /// not hijack TDLib's active download cursor or stall playback.
    pub fn read_local_only(
        &self,
        offset: u64,
        buf: &mut [u8],
        cached_file: &mut Option<(PathBuf, File)>,
    ) -> LocalStreamRead {
        if offset >= self.total_size || buf.is_empty() {
            return LocalStreamRead::Eof;
        }
        let ready: Option<(PathBuf, usize)> = {
            let inner = lock_or_recover(&self.inner);
            match &inner.status {
                StreamStatus::Canceled | StreamStatus::Failed { .. } => {
                    return LocalStreamRead::Closed;
                }
                StreamStatus::Completed { path } => {
                    let avail = self.total_size.saturating_sub(offset);
                    let len = usize::try_from(avail).unwrap_or(usize::MAX).min(buf.len());
                    Some((path.clone(), len))
                }
                StreamStatus::Active => {
                    let avail = inner.downloaded.contiguous_available_from(offset);
                    if avail > 0
                        && let Some(path) = inner.local_path.clone()
                    {
                        let len = usize::try_from(avail).unwrap_or(usize::MAX).min(buf.len());
                        Some((path, len))
                    } else {
                        None
                    }
                }
            }
        };
        let Some((path, to_read)) = ready else {
            return LocalStreamRead::Unbuffered;
        };
        let Some(slice) = buf.get_mut(..to_read) else {
            return LocalStreamRead::Closed;
        };
        match read_into_cached(cached_file, &path, offset, slice) {
            Ok(0) => LocalStreamRead::Eof,
            Ok(n) => LocalStreamRead::Data(n),
            Err(_) => LocalStreamRead::Closed,
        }
    }

    /// Non-blocking read at `offset` up to `max_len` bytes.
    pub fn try_read(&self, offset: u64, max_len: usize) -> StreamReadOutcome {
        if offset >= self.total_size || max_len == 0 {
            return StreamReadOutcome::Eof;
        }
        let (path, to_read, wake) = {
            let mut inner = lock_or_recover(&self.inner);
            match &inner.status {
                StreamStatus::Canceled => return StreamReadOutcome::Err(StreamReadError::Canceled),
                StreamStatus::Failed { reason } => {
                    return StreamReadOutcome::Err(StreamReadError::Failed(reason.clone()));
                }
                StreamStatus::Completed { path } => {
                    let avail = self.total_size.saturating_sub(offset);
                    let len = usize::try_from(avail).unwrap_or(usize::MAX).min(max_len);
                    (Some(path.clone()), len, None)
                }
                StreamStatus::Active => {
                    let avail = inner.downloaded.contiguous_available_from(offset);
                    if avail > 0
                        && let Some(path) = inner.local_path.clone()
                    {
                        let len = usize::try_from(avail).unwrap_or(usize::MAX).min(max_len);
                        let wake = maybe_schedule_read_ahead(&mut inner, offset, self.total_size);
                        (Some(path), len, wake)
                    } else {
                        let wake = schedule_miss(&mut inner, offset);
                        (None, 0, wake)
                    }
                }
            }
        };
        if let Some((wake_fn, target)) = wake {
            wake_fn(target);
        }
        let Some(path) = path else {
            return StreamReadOutcome::Pending;
        };
        match read_file_range(&path, offset, to_read) {
            Ok(bytes) if bytes.is_empty() => StreamReadOutcome::Eof,
            Ok(bytes) => StreamReadOutcome::Data(bytes),
            Err(err) => StreamReadOutcome::Err(StreamReadError::Io(err)),
        }
    }

    /// Blocking read at `offset` into `buf` for FFmpeg `AVIOContext`.
    /// Returns `Ok(0)` at EOF, `Ok(n)` with `n > 0` when bytes were read, or
    /// `Err` on cancel/failure/I/O error.
    pub fn read_blocking(
        &self,
        offset: u64,
        buf: &mut [u8],
        cached_file: &mut Option<(PathBuf, File)>,
    ) -> Result<usize, StreamReadError> {
        if offset >= self.total_size || buf.is_empty() {
            return Ok(0);
        }
        loop {
            let wake_to_send: Option<NeedWake>;
            let ready: Option<ReadyRead> = {
                let mut inner = lock_or_recover(&self.inner);
                match &inner.status {
                    StreamStatus::Canceled => return Err(StreamReadError::Canceled),
                    StreamStatus::Failed { reason } => {
                        return Err(StreamReadError::Failed(reason.clone()));
                    }
                    StreamStatus::Completed { path } => {
                        let avail = self.total_size.saturating_sub(offset);
                        let len = usize::try_from(avail).unwrap_or(usize::MAX).min(buf.len());
                        wake_to_send = None;
                        Some((path.clone(), len, None))
                    }
                    StreamStatus::Active => {
                        let avail = inner.downloaded.contiguous_available_from(offset);
                        if avail > 0
                            && let Some(path) = inner.local_path.clone()
                        {
                            let len = usize::try_from(avail).unwrap_or(usize::MAX).min(buf.len());
                            let prefetch =
                                maybe_schedule_read_ahead(&mut inner, offset, self.total_size);
                            wake_to_send = None;
                            Some((path, len, prefetch))
                        } else {
                            wake_to_send = schedule_miss(&mut inner, offset);
                            None
                        }
                    }
                }
            };

            if let Some((path, to_read, prefetch)) = ready {
                if let Some((wake_fn, target)) = prefetch {
                    wake_fn(target);
                }
                let slice = buf
                    .get_mut(..to_read)
                    .ok_or_else(|| StreamReadError::Io("read buffer out of bounds".into()))?;
                return read_into_cached(cached_file, &path, offset, slice);
            }

            if let Some((wake_fn, target)) = wake_to_send {
                wake_fn(target);
            }

            let mut inner = lock_or_recover(&self.inner);
            loop {
                match &inner.status {
                    StreamStatus::Canceled => return Err(StreamReadError::Canceled),
                    StreamStatus::Failed { reason } => {
                        return Err(StreamReadError::Failed(reason.clone()));
                    }
                    StreamStatus::Completed { .. } => break,
                    StreamStatus::Active => {
                        if inner.downloaded.contiguous_available_from(offset) > 0
                            && inner.local_path.is_some()
                        {
                            break;
                        }
                        if inner.active_download_offset.is_none()
                            && inner.last_woken_offset.is_none()
                        {
                            // A previous download stopped or cleared without satisfying `offset`;
                            // break to the outer loop so `schedule_miss` can issue a retry.
                            break;
                        }
                        inner = match self.cvar.wait(inner) {
                            Ok(guard) => guard,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                    }
                }
            }
        }
    }
}

fn schedule_miss(inner: &mut Inner, offset: u64) -> Option<(Arc<NeedDataWake>, u64)> {
    if inner.last_woken_offset == Some(offset) || inner.active_download_offset == Some(offset) {
        return None;
    }
    inner.last_woken_offset = Some(offset);
    inner.need_data_wake.clone().map(|w| (w, offset))
}

fn maybe_schedule_read_ahead(
    inner: &mut Inner,
    offset: u64,
    total_size: u64,
) -> Option<(Arc<NeedDataWake>, u64)> {
    let avail = inner.downloaded.contiguous_available_from(offset);
    if avail >= READ_AHEAD_LOW_WATER {
        return None;
    }
    let missing = inner.downloaded.next_missing_from(offset, total_size)?;
    if missing.saturating_sub(offset) > READ_AHEAD_LOW_WATER {
        return None;
    }
    if inner.last_woken_offset == Some(missing) || inner.active_download_offset == Some(missing) {
        return None;
    }
    inner.last_woken_offset = Some(missing);
    inner.need_data_wake.clone().map(|w| (w, missing))
}

fn read_file_range(path: &Path, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let mut out = vec![0u8; len];
    let n = file.read(&mut out).map_err(|e| e.to_string())?;
    out.truncate(n);
    Ok(out)
}

fn read_into_cached(
    cached_file: &mut Option<(PathBuf, File)>,
    path: &Path,
    offset: u64,
    dst: &mut [u8],
) -> Result<usize, StreamReadError> {
    let need_open = cached_file
        .as_ref()
        .is_none_or(|(cached_path, _)| cached_path != path);
    if need_open {
        let file = File::open(path).map_err(|e| StreamReadError::Io(e.to_string()))?;
        *cached_file = Some((path.to_path_buf(), file));
    }
    let Some((_, file)) = cached_file.as_mut() else {
        return Err(StreamReadError::Io("stream file unavailable".into()));
    };
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| StreamReadError::Io(e.to_string()))?;
    file.read(dst)
        .map_err(|e| StreamReadError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::envelope::LocalFileState;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn parsed_partial(
        id: i32,
        path: &str,
        size: i64,
        offset: i64,
        prefix: i64,
        active: bool,
        completed: bool,
    ) -> ParsedFile {
        ParsedFile {
            id: FileId(id),
            size,
            expected_size: size,
            remote_unique_id: "r".into(),
            local: LocalFileState::from_parts(path, true, active, completed, prefix)
                .with_prefix(offset, prefix),
        }
    }

    #[test]
    fn byte_range_set_merges_adjacent_and_overlapping_ranges() {
        let mut set = ByteRangeSet::default();
        set.insert(100, 50);
        set.insert(0, 100);
        assert_eq!(set.ranges(), std::slice::from_ref(&(0..150)));

        set.insert(200, 100);
        assert_eq!(set.ranges(), &[0..150, 200..300]);

        set.insert(140, 70);
        assert_eq!(set.ranges(), std::slice::from_ref(&(0..300)));
        assert_eq!(set.total_bytes(), 300);
        assert_eq!(set.contiguous_available_from(50), 250);
        assert_eq!(set.contiguous_available_from(300), 0);
        assert_eq!(set.next_missing_from(0, 500), Some(300));
        assert_eq!(set.next_missing_from(0, 300), None);
    }

    #[test]
    fn byte_range_set_maps_to_time_ranges() {
        let mut set = ByteRangeSet::default();
        set.insert(0, 250);
        set.insert(750, 250);
        let times = set.as_time_ranges(10.0, 1000);
        assert_eq!(times, vec![0.0..2.5, 7.5..10.0]);
    }

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("quill-video-stream-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn stream_buffer_try_read_triggers_miss_and_wakes_on_update() {
        let dir = temp_test_dir("try-read");
        let file_path = dir.join("video.bin");
        let payload: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
        {
            let mut f = File::create(&file_path).unwrap();
            f.write_all(&payload).unwrap();
        }

        let buf = StreamBuffer::new(FileId(7), 4096, "video/mp4");
        let needed = Arc::new(Mutex::new(Vec::new()));
        let needed_clone = needed.clone();
        buf.set_need_data_wake(Box::new(move |off| {
            needed_clone.lock().unwrap().push(off);
        }));
        let available_hits = Arc::new(AtomicUsize::new(0));
        let available_clone = available_hits.clone();
        buf.set_data_available_wake(Box::new(move || {
            available_clone.fetch_add(1, Ordering::SeqCst);
        }));

        // Initial miss at 3072 (e.g. moov atom at tail)
        assert_eq!(buf.try_read(3072, 512), StreamReadOutcome::Pending);
        assert_eq!(*needed.lock().unwrap(), vec![3072]);

        // Duplicate read at 3072 does not spam wake
        assert_eq!(buf.try_read(3072, 512), StreamReadOutcome::Pending);
        assert_eq!(*needed.lock().unwrap(), vec![3072]);

        // TDLib delivers [3072, 4096)
        buf.on_file_update(&parsed_partial(
            7,
            file_path.to_str().unwrap(),
            4096,
            3072,
            1024,
            true,
            false,
        ));
        assert_eq!(available_hits.load(Ordering::SeqCst), 1);

        let StreamReadOutcome::Data(read) = buf.try_read(3072, 512) else {
            panic!("expected tail bytes");
        };
        assert_eq!(read, payload[3072..3584]);
        assert_eq!(buf.buffered_time_ranges(40.0), vec![30.0..40.0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stream_buffer_blocking_read_unblocks_on_update_and_cancel() {
        let dir = temp_test_dir("blocking-read");
        let file_path = dir.join("stream.bin");
        let payload = vec![42u8; 2048];
        std::fs::write(&file_path, &payload).unwrap();

        let buf = StreamBuffer::new(FileId(9), 2048, "video/mp4");
        let buf_reader = buf.clone();
        let handle = std::thread::spawn(move || {
            let mut cached = None;
            let mut out = [0u8; 512];
            let n = buf_reader
                .read_blocking(512, &mut out, &mut cached)
                .unwrap();
            (n, out)
        });

        // Feed [512, 1024)
        buf.on_file_update(&parsed_partial(
            9,
            file_path.to_str().unwrap(),
            2048,
            512,
            512,
            true,
            false,
        ));

        let (n, out) = handle.join().unwrap();
        assert_eq!(n, 512);
        assert_eq!(out, [42u8; 512]);

        // Now test cancel unblocks a waiting read cleanly.
        let buf_reader2 = buf.clone();
        let handle2 = std::thread::spawn(move || {
            let mut cached = None;
            let mut out = [0u8; 256];
            buf_reader2.read_blocking(1536, &mut out, &mut cached)
        });
        buf.cancel();
        assert_eq!(handle2.join().unwrap(), Err(StreamReadError::Canceled));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stream_buffer_settles_with_error_when_download_stops_without_progress() {
        let buf = StreamBuffer::new(FileId(11), 4096, "video/mp4");
        let requested = Arc::new(Mutex::new(Vec::new()));
        let req_clone = requested.clone();
        let buf_for_wake = Arc::downgrade(&buf);
        buf.set_need_data_wake(Box::new(move |off| {
            if let Some(b) = buf_for_wake.upgrade() {
                b.note_download_requested(off);
            }
            req_clone.lock().unwrap().push(off);
        }));

        // Start a blocking read at offset 512.
        let buf_reader = buf.clone();
        let reader = std::thread::spawn(move || {
            let mut cached = None;
            let mut out = [0u8; 256];
            buf_reader.read_blocking(512, &mut out, &mut cached)
        });

        // Wait until the reader has issued its initial request at 512.
        while requested.lock().unwrap().is_empty() {
            std::thread::yield_now();
        }
        assert_eq!(*requested.lock().unwrap(), vec![512]);

        // Simulate TDLib stopping without delivering bytes at 512 (first stall -> retry).
        let stalled_update = parsed_partial(11, "", 4096, 512, 0, false, false);
        buf.on_file_update(&stalled_update);

        // Wait until the retry request at 512 fires.
        while requested.lock().unwrap().len() < 2 {
            std::thread::yield_now();
        }
        assert_eq!(*requested.lock().unwrap(), vec![512, 512]);

        // Second stall without progress -> transitions to Failed and unblocks reader.
        buf.on_file_update(&stalled_update);
        let res = reader.join().unwrap();
        assert!(matches!(res, Err(StreamReadError::Failed(_))));
        assert!(matches!(
            buf.try_read(512, 64),
            StreamReadOutcome::Err(StreamReadError::Failed(_))
        ));
    }

    #[test]
    fn stream_buffer_fails_immediately_when_file_cannot_be_downloaded() {
        let buf = StreamBuffer::new(FileId(12), 4096, "video/mp4");
        let unavailable = ParsedFile {
            id: FileId(12),
            size: 4096,
            expected_size: 4096,
            remote_unique_id: "r".into(),
            local: LocalFileState::from_parts("", false, false, false, 0),
        };
        buf.on_file_update(&unavailable);
        assert!(matches!(
            buf.try_read(0, 64),
            StreamReadOutcome::Err(StreamReadError::Failed(_))
        ));
    }

    #[test]
    fn read_local_only_reads_buffered_bytes_and_never_wakes_downloader() {
        let dir = temp_test_dir("local-only");
        let file_path = dir.join("partial.bin");
        let payload: Vec<u8> = (0..4096u32).map(|i| (i % 199) as u8).collect();
        std::fs::write(&file_path, &payload).unwrap();

        let buf = StreamBuffer::new(FileId(13), 4096, "video/mp4");
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = wakes.clone();
        buf.set_need_data_wake(Box::new(move |_| {
            wakes_clone.fetch_add(1, Ordering::SeqCst);
        }));

        // Nothing downloaded yet -> Unbuffered, 0 wakes.
        let mut cached = None;
        let mut out = [0u8; 256];
        assert_eq!(
            buf.read_local_only(0, &mut out, &mut cached),
            LocalStreamRead::Unbuffered
        );
        assert!(!buf.is_time_buffered(0.0, 20.0));
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        // Deliver first half [0, 2048).
        buf.on_file_update(&parsed_partial(
            13,
            file_path.to_str().unwrap(),
            4096,
            0,
            2048,
            true,
            false,
        ));
        assert!(buf.is_time_buffered(5.0, 20.0));
        assert!(!buf.is_time_buffered(15.0, 20.0));

        // Reading buffered bytes succeeds without triggering read-ahead wakes.
        assert_eq!(
            buf.read_local_only(1792, &mut out, &mut cached),
            LocalStreamRead::Data(256)
        );
        assert_eq!(&out[..256], &payload[1792..2048]);
        // Reading unbuffered tail returns Unbuffered immediately with 0 wakes.
        assert_eq!(
            buf.read_local_only(3072, &mut out, &mut cached),
            LocalStreamRead::Unbuffered
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 0);

        // EOF past total_size.
        assert_eq!(
            buf.read_local_only(4096, &mut out, &mut cached),
            LocalStreamRead::Eof
        );
        // Canceled returns Closed.
        buf.cancel();
        assert_eq!(
            buf.read_local_only(0, &mut out, &mut cached),
            LocalStreamRead::Closed
        );
        assert!(!buf.is_time_buffered(5.0, 20.0));
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
