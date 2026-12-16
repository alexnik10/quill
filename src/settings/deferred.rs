//! Settings writes that keep the disk off the UI thread.
//!
//! The atomic write syncs the file, which can stall for tens of
//! milliseconds on a slow or scanned disk. [`write_json_deferred`]
//! serializes on the caller's thread (the value is small) and hands the
//! bytes to a short-lived writer thread. Pending writes are coalesced by
//! path, so the newest bytes for a path win and earlier ones are dropped.
//! Each write is still the atomic temp-file-and-rename, and
//! [`flush_deferred_writes`] waits for everything queued, for quitting.
//! A write that fails stays queued, so reads still see it, and is tried
//! again with the next submit or the flush.

use super::{json_bytes, write_bytes_atomic};
use crate::clock::Instant;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How long [`flush_deferred_writes`] waits for a write that does not
/// finish. Each finished write starts the wait again, so a slow disk still
/// writes the whole queue and only a stuck one is given up on.
const STALL_BUDGET: Duration = Duration::from_secs(10);

type Sink = dyn Fn(&Path, &[u8]) -> std::io::Result<()> + Send + Sync;

#[derive(Default)]
struct State {
    /// Kept until the bytes are on disk, so a read during the write sees them.
    pending: HashMap<PathBuf, Queued>,
    writer: Writer,
    /// Writes the sink has finished, ok or not, so a wait can tell a slow
    /// disk from a stuck one.
    finished: u64,
    failure: Option<std::io::Error>,
    /// Folders being deleted: a submit under one is dropped, so a write
    /// from another thread cannot recreate the folder.
    closed: Vec<PathBuf>,
}

/// Whether a writer is draining the queue.
#[derive(Default)]
enum Writer {
    #[default]
    Idle,
    Running {
        /// Who drains: a thread whose end is seen even if it never cleared
        /// the stage, or the caller of `flush`.
        drainer: Drainer,
        /// The path the writer is writing now, so a discard can wait for
        /// it.
        in_flight: Option<PathBuf>,
    },
}

enum Drainer {
    Thread(std::thread::JoinHandle<()>),
    /// `flush` drains on its own thread when none could start.
    Caller,
}

enum Queued {
    Ready(Arc<Vec<u8>>),
    /// The last try failed: the writer leaves it until a submit or a
    /// flush asks for another.
    Failed(Arc<Vec<u8>>),
}

impl Queued {
    fn bytes(&self) -> &Arc<Vec<u8>> {
        match self {
            Self::Ready(bytes) | Self::Failed(bytes) => bytes,
        }
    }

    fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }
}

impl State {
    fn has_work(&self) -> bool {
        self.pending.values().any(|queued| !queued.is_failed())
    }

    fn retry_failed(&mut self) {
        for queued in self.pending.values_mut() {
            if let Queued::Failed(bytes) = queued {
                *queued = Queued::Ready(bytes.clone());
            }
        }
    }

    /// A writer is draining: its thread is still alive, or `flush` drains.
    fn writer_running(&self) -> bool {
        match &self.writer {
            Writer::Running {
                drainer: Drainer::Thread(thread),
                ..
            } => !thread.is_finished(),
            Writer::Running {
                drainer: Drainer::Caller,
                ..
            } => true,
            Writer::Idle => false,
        }
    }

    /// The places a writer starts or stops.
    fn start_writer(&mut self, drainer: Drainer) {
        self.writer = Writer::Running {
            drainer,
            in_flight: None,
        };
    }

    fn stop_writer(&mut self) {
        self.writer = Writer::Idle;
    }

    fn in_flight(&self) -> Option<&Path> {
        match &self.writer {
            Writer::Running { in_flight, .. } => in_flight.as_deref(),
            Writer::Idle => None,
        }
    }

    fn set_in_flight(&mut self, path: Option<PathBuf>) {
        if let Writer::Running { in_flight, .. } = &mut self.writer {
            *in_flight = path;
        }
    }
}

struct Shared {
    state: Mutex<State>,
    idle: Condvar,
    sink: Box<Sink>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Coalescing, latest-wins background writer.
#[derive(Clone)]
pub(crate) struct DeferredWriter {
    shared: Arc<Shared>,
}

impl DeferredWriter {
    pub(crate) fn new(sink: Box<Sink>) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                idle: Condvar::new(),
                sink,
            }),
        }
    }

    /// Queue `bytes` for `path`, replacing anything still queued for it.
    pub(crate) fn submit(&self, path: PathBuf, bytes: Vec<u8>) {
        let mut state = self.shared.lock();
        if state.closed.iter().any(|folder| path.starts_with(folder)) {
            return;
        }
        state.retry_failed();
        state.pending.insert(path, Queued::Ready(Arc::new(bytes)));
        if !state.writer_running() {
            // Started under the lock, so a submit from another thread sees
            // either a running writer or none, never one that is about to
            // be given up. With no thread to write on, the bytes stay
            // queued (reads still see them), so the UI thread never waits
            // for the disk. The next submit tries a thread again, and
            // `flush` writes them at quit.
            match self.spawn_writer() {
                Some(thread) => state.start_writer(Drainer::Thread(thread)),
                None => state.stop_writer(),
            }
        }
    }

    /// The bytes still queued for `path`, so a read sees a write that has
    /// not reached the disk yet.
    pub(crate) fn pending(&self, path: &Path) -> Option<Vec<u8>> {
        self.shared
            .lock()
            .pending
            .get(path)
            .map(|queued| queued.bytes().as_ref().clone())
    }

    /// The latest write that failed since the last call, for the status note.
    pub(crate) fn take_failure(&self) -> Option<std::io::Error> {
        self.shared.lock().failure.take()
    }

    fn spawn_writer(&self) -> Option<std::thread::JoinHandle<()>> {
        let this = self.clone();
        std::thread::Builder::new()
            .name("quill-settings-writer".into())
            .spawn(move || this.drain())
            .ok()
    }

    /// Write what is queued until nothing is left, then mark the writer
    /// stopped. Runs on the writer thread, or inside `flush` if none could
    /// start.
    fn drain(&self) {
        let _stopped = WriterExit(self);
        loop {
            let batch = {
                let mut state = self.shared.lock();
                if !state.has_work() {
                    state.stop_writer();
                    self.shared.idle.notify_all();
                    return;
                }
                state
                    .pending
                    .iter()
                    .filter(|(_, queued)| !queued.is_failed())
                    .map(|(path, queued)| (path.clone(), queued.bytes().clone()))
                    .collect::<Vec<_>>()
            };
            for (path, bytes) in batch {
                {
                    let mut state = self.shared.lock();
                    let current = state
                        .pending
                        .get(&path)
                        .is_some_and(|queued| Arc::ptr_eq(queued.bytes(), &bytes));
                    if !current {
                        // Replaced or discarded since the batch was taken.
                        continue;
                    }
                    state.set_in_flight(Some(path.clone()));
                }
                let written = (self.shared.sink)(&path, &bytes);
                let mut state = self.shared.lock();
                state.set_in_flight(None);
                state.finished += 1;
                self.shared.idle.notify_all();
                let current = state
                    .pending
                    .get_mut(&path)
                    .filter(|queued| Arc::ptr_eq(queued.bytes(), &bytes));
                match written {
                    Ok(()) => {
                        if current.is_some() {
                            state.pending.remove(&path);
                        }
                    }
                    Err(err) => {
                        if let Some(queued) = current {
                            *queued = Queued::Failed(bytes.clone());
                        }
                        state.failure = Some(err);
                    }
                }
            }
        }
    }

    /// Wait until every queued write has been tried, failed ones once
    /// more, or until `stall` passes with no write finishing.
    pub(crate) fn flush(&self, stall: Duration) {
        let mut state = self.shared.lock();
        state.retry_failed();
        let mut stalled = Stall::new(stall, state.finished);
        while state.writer_running() || state.has_work() {
            if !state.writer_running() {
                // Queued with no writer (its thread never started): write
                // here, the one place that is allowed to wait for the disk.
                state.start_writer(Drainer::Caller);
                drop(state);
                self.drain();
                state = self.shared.lock();
                continue;
            }
            let Some(left) = stalled.left(state.finished) else {
                return;
            };
            state = self.wait(state, left);
        }
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, left: Duration) -> MutexGuard<'a, State> {
        match self.shared.idle.wait_timeout(state, left) {
            Ok((state, _)) => state,
            Err(poisoned) => poisoned.into_inner().0,
        }
    }

    /// Drop every write queued under `folder`, refuse new ones until the
    /// returned mark drops, and wait for one already on its way there, so
    /// nothing recreates the folder while it is removed. `None`: that
    /// write was still stuck after `stall`.
    pub(crate) fn close_under(&self, folder: &Path, stall: Duration) -> Option<ClosedFolder> {
        let mut state = self.shared.lock();
        state.closed.push(folder.to_path_buf());
        let closed = ClosedFolder {
            writer: self.clone(),
            folder: folder.to_path_buf(),
        };
        state.pending.retain(|path, _| !path.starts_with(folder));
        let mut stalled = Stall::new(stall, state.finished);
        while state
            .in_flight()
            .is_some_and(|path| path.starts_with(folder))
        {
            let Some(left) = stalled.left(state.finished) else {
                drop(state);
                return None;
            };
            state = self.wait(state, left);
        }
        Some(closed)
    }
}

/// Leaves the writer stopped however `drain` ends. A sink that panics must
/// not leave `writer_running` set, or no later submit would start a writer
/// and quit would wait out its whole stall budget.
struct WriterExit<'a>(&'a DeferredWriter);

impl Drop for WriterExit<'_> {
    fn drop(&mut self) {
        // A clean exit already cleared the flag under the lock, and another
        // writer may have started since: only an unwind acts here.
        if !std::thread::panicking() {
            return;
        }
        let mut state = self.0.shared.lock();
        let cut_short = state.in_flight().map(Path::to_path_buf);
        if let Some(path) = cut_short {
            // Cut short inside the sink: the bytes stay queued as failed,
            // for the next submit or the flush to try again.
            if let Some(queued) = state.pending.get_mut(&path) {
                *queued = Queued::Failed(queued.bytes().clone());
            }
            state.failure = Some(std::io::Error::other(crate::lang::tr(
                crate::lang::keys::Q_OPS_ERR_SETTINGS_WRITER_STOPPED,
            )));
            state.finished += 1;
        }
        state.stop_writer();
        self.0.shared.idle.notify_all();
    }
}

/// A folder the writer refuses writes under, until this drops.
pub(crate) struct ClosedFolder {
    writer: DeferredWriter,
    folder: PathBuf,
}

impl Drop for ClosedFolder {
    fn drop(&mut self) {
        let mut state = self.writer.shared.lock();
        if let Some(at) = state.closed.iter().position(|f| *f == self.folder) {
            state.closed.swap_remove(at);
        }
    }
}

/// A wait that gives up once `budget` passes with no write finishing.
struct Stall {
    budget: Duration,
    finished: u64,
    since: Instant,
}

impl Stall {
    fn new(budget: Duration, finished: u64) -> Self {
        Self {
            budget,
            finished,
            since: Instant::now(),
        }
    }

    /// How long to wait more, or `None` once the budget is spent.
    fn left(&mut self, finished: u64) -> Option<Duration> {
        if finished != self.finished {
            self.finished = finished;
            self.since = Instant::now();
        }
        self.budget
            .checked_sub(self.since.elapsed())
            .filter(|left| !left.is_zero())
    }
}

#[cfg(not(test))]
fn global() -> &'static DeferredWriter {
    static WRITER: std::sync::OnceLock<DeferredWriter> = std::sync::OnceLock::new();
    WRITER.get_or_init(|| DeferredWriter::new(Box::new(write_bytes_atomic)))
}

/// Each test thread has its own writer, so one test's held or slow write
/// never holds up another test's flush.
#[cfg(test)]
fn global() -> &'static DeferredWriter {
    thread_local! {
        static WRITER: &'static DeferredWriter = Box::leak(Box::new(test_gate::writer()));
    }
    WRITER.with(|writer| *writer)
}

/// A settings write that failed on the writer thread since the last call.
pub fn take_deferred_write_failure() -> Option<std::io::Error> {
    global().take_failure()
}

/// Raise the status note for a settings write that failed outside the
/// queue (the window geometry's own writer), so it is reported the same way.
pub(super) fn note_write_failure(err: std::io::Error) {
    global().shared.lock().failure = Some(err);
}

/// Holds the test thread's writer before it writes one path, so a test can
/// look at the state while that write is still waiting.
#[cfg(test)]
pub(crate) mod test_gate {
    use super::DeferredWriter;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};

    type Gates = Arc<Mutex<HashMap<PathBuf, Receiver<()>>>>;

    thread_local! {
        static GATES: Gates = Gates::default();
    }

    /// The writer of this thread, which waits at its gates.
    pub(super) fn writer() -> DeferredWriter {
        let gates = GATES.with(Gates::clone);
        DeferredWriter::new(Box::new(move |path, bytes| {
            let gate = gates.lock().ok().and_then(|mut gates| gates.remove(path));
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            super::write_bytes_atomic(path, bytes)
        }))
    }

    /// Block this thread's writes of `path` until the returned sender
    /// sends or drops.
    pub(crate) fn hold(path: &Path) -> Sender<()> {
        let (open, gate) = channel();
        GATES.with(|gates| {
            if let Ok(mut gates) = gates.lock() {
                gates.insert(path.to_path_buf(), gate);
            }
        });
        open
    }
}

/// Save `value` as JSON at `path` without waiting for the disk. A newer
/// call for the same path replaces one still waiting. A failure, and a
/// value that cannot be serialized, reach the user as the one status note
/// read through [`take_deferred_write_failure`].
pub(crate) fn write_json_deferred<T: Serialize>(path: &Path, value: &T) {
    match json_bytes(value) {
        Ok(bytes) => global().submit(path.to_path_buf(), bytes),
        Err(err) => global().shared.lock().failure = Some(err),
    }
}

/// The bytes of `path`, from the queue when a write is still waiting.
pub(crate) fn read_with_pending(path: &Path) -> std::io::Result<Vec<u8>> {
    match global().pending(path) {
        Some(bytes) => Ok(bytes),
        None => std::fs::read(path),
    }
}

/// Drop the writes queued under `folder`, which is about to be deleted,
/// and refuse new ones while the returned mark lives. `None`: a write into
/// it is stuck on the disk.
pub(crate) fn close_deferred_writes_under(folder: &Path) -> Option<ClosedFolder> {
    global().close_under(folder, STALL_BUDGET)
}

/// Wait for every deferred write, or until the disk stops finishing them;
/// call when the app quits.
pub fn flush_deferred_writes() {
    global().flush(STALL_BUDGET);
}

#[cfg(test)]
mod tests {
    use super::DeferredWriter;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<(PathBuf, Vec<u8>)>>>;

    /// A writer whose sink tells `entered` it started, then waits on `gate`.
    fn recording(gate: Option<(mpsc::Receiver<()>, mpsc::Sender<()>)>) -> (DeferredWriter, Log) {
        let log: Log = Arc::default();
        let seen = log.clone();
        let gate = Mutex::new(gate);
        let writer = DeferredWriter::new(Box::new(move |path, bytes| {
            if let Ok(gate) = gate.lock()
                && let Some((gate, entered)) = gate.as_ref()
            {
                let _ = entered.send(());
                let _ = gate.recv();
            }
            if let Ok(mut log) = seen.lock() {
                log.push((path.to_path_buf(), bytes.to_vec()));
            }
            Ok(())
        }));
        (writer, log)
    }

    #[test]
    fn last_write_wins_while_a_write_is_in_flight() {
        let (open, gate) = mpsc::channel();
        let (entered_tx, entered) = mpsc::channel();
        let (writer, log) = recording(Some((gate, entered_tx)));
        let path = PathBuf::from("/x/prefs.json");
        writer.submit(path.clone(), b"a".to_vec());
        assert!(entered.recv().is_ok());
        // The first write is stuck in the sink; these queue behind it.
        writer.submit(path.clone(), b"b".to_vec());
        writer.submit(path.clone(), b"c".to_vec());
        assert_eq!(writer.pending(&path), Some(b"c".to_vec()));
        for _ in 0..3 {
            let _ = open.send(());
        }
        writer.flush(super::STALL_BUDGET);
        let written: Vec<Vec<u8>> = log
            .lock()
            .map(|l| l.iter().map(|(_, b)| b.clone()).collect())
            .unwrap_or_default();
        assert_eq!(written, vec![b"a".to_vec(), b"c".to_vec()]);
        assert_eq!(writer.pending(&path), None);
    }

    #[test]
    fn different_paths_are_each_written_and_flush_waits() {
        let (writer, log) = recording(None);
        for name in ["a.json", "b.json", "c.json"] {
            writer.submit(Path::new("/x").join(name), name.as_bytes().to_vec());
        }
        writer.flush(super::STALL_BUDGET);
        let count = log.lock().map(|l| l.len()).unwrap_or(0);
        assert_eq!(count, 3);
    }

    #[test]
    fn writes_reach_disk_atomically_and_flush_on_quit() {
        let dir = std::env::temp_dir().join(format!("quill-deferred-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("prefs.json");
        let writer = DeferredWriter::new(Box::new(|path, bytes| {
            super::write_bytes_atomic(path, bytes)
        }));
        writer.submit(path.clone(), b"{\"a\":1}".to_vec());
        writer.submit(path.clone(), b"{\"a\":2}".to_vec());
        writer.flush(super::STALL_BUDGET);
        assert_eq!(std::fs::read(&path).ok(), Some(b"{\"a\":2}".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bytes_queued_without_a_writer_stay_readable_and_flush_writes_them() {
        let (writer, log) = recording(None);
        let path = PathBuf::from("/x/stuck.json");
        // The state `submit` leaves when its writer thread cannot start.
        writer
            .shared
            .lock()
            .pending
            .insert(path.clone(), super::Queued::Ready(Arc::new(b"q".to_vec())));
        assert_eq!(writer.pending(&path), Some(b"q".to_vec()));
        assert_eq!(log.lock().map(|l| l.len()).unwrap_or(9), 0);
        writer.flush(super::STALL_BUDGET);
        assert_eq!(log.lock().map(|l| l.len()).unwrap_or(0), 1);
        assert_eq!(writer.pending(&path), None);
    }

    #[test]
    fn a_sink_that_panics_does_not_stop_later_writes() {
        let calls = Arc::new(Mutex::new(0u32));
        let (seen, written) = (calls.clone(), Log::default());
        let log = written.clone();
        let writer = DeferredWriter::new(Box::new(move |path, bytes| {
            let first = seen.lock().map(|mut n| (*n, *n += 1).0).unwrap_or(1) == 0;
            if first {
                panic!("sink panic");
            }
            if let Ok(mut log) = log.lock() {
                log.push((path.to_path_buf(), bytes.to_vec()));
            }
            Ok(())
        }));
        let (first, second) = (PathBuf::from("/x/a.json"), PathBuf::from("/x/b.json"));
        writer.submit(first.clone(), b"a".to_vec());
        writer.flush(super::STALL_BUDGET);
        assert_eq!(writer.pending(&first), Some(b"a".to_vec()), "kept queued");
        assert!(writer.take_failure().is_some());
        writer.submit(second.clone(), b"b".to_vec());
        writer.flush(super::STALL_BUDGET);
        let mut on_disk = written.lock().map(|l| l.clone()).unwrap_or_default();
        on_disk.sort();
        assert_eq!(
            on_disk,
            vec![(first, b"a".to_vec()), (second, b"b".to_vec())]
        );
    }

    /// A guard dropped by a writer that finished cleanly must leave the
    /// flag alone: another writer may have started since it cleared it.
    #[test]
    fn a_clean_writer_exit_leaves_the_running_flag_to_the_next_writer() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (open, gate) = mpsc::channel::<()>();
        let (entered_tx, entered) = mpsc::channel();
        let (active, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (now, peak) = (active.clone(), most.clone());
        let gate = Mutex::new(gate);
        let writer = DeferredWriter::new(Box::new(move |_, _| {
            let running = now.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(running, Ordering::SeqCst);
            let _ = entered_tx.send(());
            if let Ok(gate) = gate.lock() {
                let _ = gate.recv();
            }
            now.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        }));
        writer.submit(PathBuf::from("/x/a.json"), b"a".to_vec());
        assert!(entered.recv().is_ok(), "the writer is inside the sink");
        // An earlier writer's guard drops cleanly while this one runs.
        drop(super::WriterExit(&writer));
        assert!(
            writer.shared.lock().writer_running(),
            "still marked running"
        );
        writer.submit(PathBuf::from("/x/b.json"), b"b".to_vec());
        for _ in 0..2 {
            let _ = open.send(());
        }
        writer.flush(super::STALL_BUDGET);
        assert_eq!(most.load(Ordering::SeqCst), 1, "one writer at a time");
        assert_eq!(writer.pending(Path::new("/x/b.json")), None);
    }

    #[test]
    fn a_failed_write_is_reported_once() {
        let writer = DeferredWriter::new(Box::new(|_, _| Err(std::io::Error::other("disk full"))));
        assert!(writer.take_failure().is_none());
        writer.submit(PathBuf::from("/x/a.json"), b"a".to_vec());
        writer.flush(super::STALL_BUDGET);
        let failure = writer.take_failure().map(|err| err.to_string());
        assert_eq!(failure.as_deref(), Some("disk full"));
        assert!(writer.take_failure().is_none());
    }

    #[test]
    fn a_failed_write_stays_queued_and_the_next_submit_tries_it_again() {
        let full = Arc::new(Mutex::new(true));
        let (seen, disk) = (Log::default(), full.clone());
        let written = seen.clone();
        let writer = DeferredWriter::new(Box::new(move |path, bytes| {
            if disk.lock().map(|full| *full).unwrap_or(false) {
                return Err(std::io::Error::other("disk full"));
            }
            if let Ok(mut log) = written.lock() {
                log.push((path.to_path_buf(), bytes.to_vec()));
            }
            Ok(())
        }));
        let (prefs, other) = (PathBuf::from("/x/prefs.json"), PathBuf::from("/x/b.json"));
        writer.submit(prefs.clone(), b"kept".to_vec());
        writer.flush(super::STALL_BUDGET);
        assert_eq!(writer.pending(&prefs), Some(b"kept".to_vec()));
        assert!(writer.take_failure().is_some());
        if let Ok(mut full) = full.lock() {
            *full = false;
        }
        writer.submit(other.clone(), b"b".to_vec());
        writer.flush(super::STALL_BUDGET);
        assert_eq!(writer.pending(&prefs), None);
        let mut on_disk = seen.lock().map(|l| l.clone()).unwrap_or_default();
        on_disk.sort();
        assert_eq!(
            on_disk,
            vec![(other, b"b".to_vec()), (prefs, b"kept".to_vec())]
        );
    }

    #[test]
    fn a_write_on_its_way_to_disk_stays_readable() {
        let (open, gate) = mpsc::channel();
        let (entered_tx, entered) = mpsc::channel();
        let (writer, _log) = recording(Some((gate, entered_tx)));
        let path = PathBuf::from("/x/prefs.json");
        writer.submit(path.clone(), b"a".to_vec());
        assert!(entered.recv().is_ok());
        assert_eq!(writer.pending(&path), Some(b"a".to_vec()));
        let _ = open.send(());
        writer.flush(super::STALL_BUDGET);
        assert_eq!(writer.pending(&path), None);
    }

    #[test]
    fn a_discard_drops_the_writes_under_a_folder_only() {
        let (writer, log) = recording(None);
        let (gone, kept) = (PathBuf::from("/x/acct/a.json"), PathBuf::from("/x/b.json"));
        for path in [&gone, &kept] {
            writer
                .shared
                .lock()
                .pending
                .insert(path.clone(), super::Queued::Failed(Arc::new(b"q".to_vec())));
        }
        assert!(
            writer
                .close_under(Path::new("/x/acct"), super::STALL_BUDGET)
                .is_some()
        );
        assert_eq!(writer.pending(&gone), None);
        writer.flush(super::STALL_BUDGET);
        let written: Vec<PathBuf> = log
            .lock()
            .map(|l| l.iter().map(|(path, _)| path.clone()).collect())
            .unwrap_or_default();
        assert_eq!(written, vec![kept]);
    }

    #[test]
    fn a_flush_gives_up_on_a_stuck_write_and_keeps_it_queued() {
        let (open, gate) = mpsc::channel();
        let (entered_tx, entered) = mpsc::channel();
        let (writer, log) = recording(Some((gate, entered_tx)));
        let path = PathBuf::from("/x/prefs.json");
        writer.submit(path.clone(), b"a".to_vec());
        assert!(entered.recv().is_ok());
        // The write never finishes while the gate is shut: quit goes on.
        writer.flush(std::time::Duration::ZERO);
        assert_eq!(writer.pending(&path), Some(b"a".to_vec()));
        assert!(
            writer
                .close_under(Path::new("/x"), std::time::Duration::ZERO)
                .is_none()
        );
        assert_eq!(log.lock().map(|l| l.len()).unwrap_or(9), 0);
        let _ = open.send(());
        writer.flush(super::STALL_BUDGET);
        assert_eq!(log.lock().map(|l| l.len()).unwrap_or(0), 1);
    }

    #[test]
    fn a_write_under_a_folder_being_deleted_is_refused_until_the_delete_returns() {
        let (writer, log) = recording(None);
        let inside = PathBuf::from("/x/acct/a.json");
        let closed = writer.close_under(Path::new("/x/acct"), super::STALL_BUDGET);
        assert!(closed.is_some());
        writer.submit(inside.clone(), b"late".to_vec());
        assert_eq!(writer.pending(&inside), None, "refused while it is deleted");
        drop(closed);
        writer.submit(inside.clone(), b"new".to_vec());
        writer.flush(super::STALL_BUDGET);
        let written: Vec<(PathBuf, Vec<u8>)> = log.lock().map(|l| l.clone()).unwrap_or_default();
        assert_eq!(written, vec![(inside, b"new".to_vec())]);
    }
}
