//! The state the UI and the workers share: open clips, their stores, the
//! frames asked for and the frames drawn.
#![deny(clippy::indexing_slicing)]

use super::store::{Store, StoredFrame};
use super::{Cancel, ClipInfo, ClipKey, ClipView, DecodeAll, Origin, Rendered, Timeline};
use crate::clock::Instant;
use crate::locks::lock_or_recover;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// A clip drawn this recently keeps its stored frames under pressure:
/// evicting what is on screen would only draw it again next frame.
const ON_SCREEN: Duration = Duration::from_millis(500);
/// Frames asked for at once, per clip.
const MAX_WANTED: usize = 8;
/// Frames a worker draws in a row while a clip waits for it to open.
const FRAMES_BEFORE_OPEN: u32 = 8;

/// What the engine did, for the decision doc's measurements and
/// `QUILL_TRACE_STICKERS`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EngineStats {
    /// Frames ThorVG drew, and the time it took.
    pub drawn: u64,
    pub draw_time: Duration,
    /// Frames unpacked from a store, and the time it took.
    pub unpacked: u64,
    pub unpack_time: Duration,
    /// Time spent packing drawn frames into the store.
    pub pack_time: Duration,
    /// Bytes held by the stores, and by the open clips' sources.
    pub store_bytes: usize,
    pub source_bytes: usize,
    pub clips: usize,
    /// Stores dropped to stay under the budget.
    pub evicted: u64,
    /// Open clips held to their file's rate.
    pub coarse: usize,
}

pub(super) struct Clip {
    /// Tells this opening of its key from one closed before: work handed
    /// out for that one must not land in this one.
    pub(super) id: u64,
    pub(super) worker: usize,
    /// Where it stands: waiting for a worker, opening, ready or drawing.
    pub(super) stage: Stage,
    pub(super) store: Store,
    /// Frames decoded up front live only in the store: dropping it closes
    /// the clip.
    pub(super) store_only: bool,
    /// What its source holds besides the store (canvas, last frame).
    pub(super) source_bytes: usize,
    pub(super) wanted: VecDeque<u32>,
    pub(super) used: Instant,
    /// Round-robin order among a worker's clips.
    pub(super) served: u64,
    pub(super) cancel: Cancel,
    pub(super) draw_cost: DrawCost,
    /// Its frames draw too slowly for the fine grid: it plays at its
    /// file's own rate from then on, so it never falls behind.
    pub(super) coarse: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TakenBy {
    Worker,
    Opener,
}

/// The thread (a draw worker or an opener, by index) a clip was handed to.
/// Only the engine's state makes one, when it hands a clip out
/// ([`State::next_job`], [`State::next_decode`]); the thread passes it back
/// with the open, which lands only for the thread the clip holds. The
/// thread's `WorkerEnd` fails every clip that holds it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Taking {
    by: TakenBy,
    index: usize,
}

impl Taking {
    fn worker(index: usize) -> Self {
        Self {
            by: TakenBy::Worker,
            index,
        }
    }

    fn opener(index: usize) -> Self {
        Self {
            by: TakenBy::Opener,
            index,
        }
    }

    /// A ticket of draw worker `index` that the state did not hand out.
    #[cfg(test)]
    pub(super) fn forged_worker(index: usize) -> Self {
        Self::worker(index)
    }
}

/// A clip's stage: one value for what the worker holding it is doing.
pub(super) enum Stage {
    /// Not taken yet: a worker takes `Origin` to open it.
    Waiting(Origin),
    /// A thread has taken it and is opening or decoding it: a draw worker
    /// (opening it, or decoding with no opener thread running) or an opener
    /// thread. The thread's `WorkerEnd` fails it if the thread ends first,
    /// and only that thread's open lands.
    Decoding {
        by: Taking,
    },
    /// Open, and no worker is on it.
    Ready(Open),
    /// Open, and a worker is drawing frame `index`.
    Drawing {
        open: Open,
        index: u32,
    },
    Failed(String),
}

/// Whether a drawn frame of an open clip was handed out yet: the first one
/// wakes the UI, for the still a view waits on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FirstFrame {
    Awaited,
    Handed,
}

/// An open clip: what it holds and how far its first frame got.
#[derive(Clone, Copy)]
pub(super) struct Open {
    pub(super) info: ClipInfo,
    first_frame: FirstFrame,
}

impl Open {
    pub(super) fn new(info: ClipInfo) -> Self {
        Self {
            info,
            first_frame: FirstFrame::Awaited,
        }
    }
}

impl Stage {
    /// What the UI sees: a clip not open yet is opening.
    pub(super) fn state(&self) -> ClipView {
        match self {
            Self::Waiting(_) | Self::Decoding { .. } => ClipView::Opening,
            Self::Ready(open) | Self::Drawing { open, .. } => ClipView::Ready(open.info),
            Self::Failed(error) => ClipView::Failed(error.clone()),
        }
    }

    /// A worker is on it.
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Decoding { .. } | Self::Drawing { .. })
    }

    fn decoding_on(&self, index: usize) -> bool {
        matches!(self, Self::Decoding { by } if *by == Taking::opener(index))
    }

    /// Whether `taking` is the thread this clip was handed to, so its open
    /// may land.
    pub(super) fn taken_by(&self, taking: Taking) -> bool {
        matches!(self, Self::Decoding { by } if *by == taking)
    }

    fn drawing(&self) -> Option<u32> {
        match self {
            Self::Drawing { index, .. } => Some(*index),
            _ => None,
        }
    }

    fn info(&self) -> Option<&ClipInfo> {
        match self {
            Self::Ready(open) | Self::Drawing { open, .. } => Some(&open.info),
            _ => None,
        }
    }

    pub(super) fn failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    /// The frame came back: ready again. No effect on any other stage.
    pub(super) fn frame_done(&mut self) {
        if let Self::Drawing { open, .. } = self {
            *self = Self::Ready(*open);
        }
    }

    /// A drawn frame is handed out: true for the first one of this opening
    /// (a clip closed and opened again starts over with a new [`Clip`]).
    pub(super) fn hand_out_frame(&mut self) -> bool {
        let (Self::Ready(open) | Self::Drawing { open, .. }) = self else {
            return false;
        };
        std::mem::replace(&mut open.first_frame, FirstFrame::Handed) == FirstFrame::Awaited
    }
}

impl Clip {
    /// Notes that one of its frames took `draw` to draw.
    pub(super) fn note_draw(&mut self, draw: Duration) {
        if let Some(info) = self.stage.info() {
            self.coarse |= self.draw_cost.note(draw, info.timeline);
        }
    }
}

/// Draws averaged before a clip may drop to its file's rate.
const SETTLED: u32 = 8;

/// How long a clip's frames take to draw, averaged slowly enough that one
/// cold or preempted draw can't pass for a slow clip.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DrawCost {
    /// Draws seen, the first included.
    seen: u32,
    average: Duration,
}

impl DrawCost {
    /// Notes one draw; true once the average settled too slow for
    /// `timeline`'s fine grid. The first draw is left out: it opens the
    /// canvas and runs cold.
    pub(super) fn note(&mut self, draw: Duration, timeline: Timeline) -> bool {
        self.seen = self.seen.saturating_add(1);
        let Some(averaged) = self.seen.checked_sub(1).filter(|n| *n > 0) else {
            return false;
        };
        let window = averaged.min(SETTLED);
        self.average = (self.average * (window - 1) + draw) / window;
        averaged >= SETTLED && too_slow_for_grid(self.average, timeline)
    }
}

/// Whether frames that take `draw_cost` to draw can't keep up with
/// `timeline`'s fine grid. A worker draws one clip's frames one at a time,
/// and needs room for the other clips it owns and for slower frames.
pub(super) fn too_slow_for_grid(draw_cost: Duration, timeline: Timeline) -> bool {
    let grid = timeline.grid_fps();
    timeline.step > 1
        && grid.is_finite()
        && grid > 0.0
        && draw_cost > Duration::from_secs_f64(COARSE_SHARE / grid)
}

/// The share of a grid frame's time one frame may take to draw before its
/// clip drops to the file's own rate.
const COARSE_SHARE: f64 = 0.4;

pub(super) enum Job {
    /// Open a TGS clip.
    Open {
        key: ClipKey,
        id: u64,
        path: PathBuf,
        /// The worker that took it.
        taking: Taking,
    },
    /// Decode a clip whose frames all come up front: on the opener
    /// threads, or on its worker when none started.
    Decode {
        key: ClipKey,
        id: u64,
        taking: Taking,
        decode: DecodeAll,
        cancel: Cancel,
    },
    Frame {
        key: ClipKey,
        id: u64,
        index: u32,
        /// The frame's stored data, if it was drawn before.
        stored: Option<StoredFrame>,
    },
}

pub(super) struct State {
    pub(super) clips: HashMap<ClipKey, Clip>,
    pub(super) rendered: Vec<Rendered>,
    /// Clips each worker must drop.
    pub(super) closed: Vec<Vec<ClipKey>>,
    /// Stores of closed clips and evicted ones, for a worker to free
    /// outside the lock: each block a large allocation going back to the
    /// system, which the UI thread (closing clips) should not wait for.
    pub(super) freed: Vec<Store>,
    pub(super) stop: bool,
    /// Whether each draw worker (by index) still runs. A clip assigned to
    /// one that is gone fails at once, and no new clip goes to it.
    workers: Vec<WorkerLife>,
    /// Whether each opener thread (by index) still runs. A clip one was
    /// decoding fails when it ends; with none left the draw workers decode.
    openers: Vec<WorkerLife>,
    pub(super) budget: usize,
    pub(super) store_bytes: usize,
    pub(super) stats: EngineStats,
    served: u64,
    /// The last clip id handed out.
    opened: u64,
    /// Frames each worker drew in a row while one of its clips waited to
    /// open.
    frames_in_a_row: Vec<u32>,
}

pub(super) struct Shared {
    pub(super) state: Mutex<State>,
    pub(super) work: Condvar,
    /// Signalled when a worker runs out of work or ends.
    pub(super) drained: Condvar,
    pub(super) waker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Shared {
    /// Tell the UI frames are ready.
    pub(super) fn wake(&self) {
        let waker = lock_or_recover(&self.waker).clone();
        if let Some(waker) = waker {
            waker();
        }
    }
}

/// Starts a named thread running the body.
pub(super) type Spawn = dyn Fn(String, Box<dyn FnOnce() + Send>) -> std::io::Result<()>;

/// Whether a draw worker's thread is still running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorkerLife {
    Alive,
    Gone,
}

/// Which thread a [`WorkerEnd`] stands for.
#[derive(Clone, Copy)]
enum Thread {
    Draw(usize),
    Opener(usize),
}

/// Held by a worker's thread: it goes on return, on a panic, and with the
/// closure of a thread that never started. The clips the thread held end
/// as failed.
struct WorkerEnd(Arc<Shared>, Thread);

impl Drop for WorkerEnd {
    fn drop(&mut self) {
        let failed = {
            let mut state = lock_or_recover(&self.0.state);
            match self.1 {
                Thread::Draw(index) => state.worker_ended(index),
                Thread::Opener(index) => state.opener_ended(index),
            }
        };
        self.0.drained.notify_all();
        self.0.work.notify_all();
        if failed {
            self.0.wake();
        }
    }
}

impl State {
    /// Draw worker `index` ended: its clips will never draw again, so they
    /// fail (their views rest on the still) instead of waiting for it.
    /// True when a clip changed.
    fn worker_ended(&mut self, index: usize) -> bool {
        if let Some(life) = self.workers.get_mut(index) {
            *life = WorkerLife::Gone;
        }
        let mut changed = false;
        for clip in self.clips.values_mut().filter(|clip| clip.worker == index) {
            if clip.stage.failed() {
                continue;
            }
            clip.stage = Stage::Failed("the sticker worker ended".to_string());
            clip.wanted.clear();
            changed = true;
        }
        changed
    }

    /// Opener `index` ended: the clip it was decoding will never finish. With
    /// no opener left the draw workers decode what still waits. True when a
    /// clip changed.
    fn opener_ended(&mut self, index: usize) -> bool {
        if let Some(life) = self.openers.get_mut(index) {
            *life = WorkerLife::Gone;
        }
        let mut changed = false;
        for clip in self.clips.values_mut() {
            if clip.stage.decoding_on(index) {
                clip.stage = Stage::Failed("the sticker decoder ended".to_string());
                clip.wanted.clear();
                changed = true;
            }
        }
        changed
    }

    /// No opener thread runs (none started, or all ended): the draw workers
    /// decode their own clips.
    fn workers_decode(&self) -> bool {
        self.openers.iter().all(|life| *life == WorkerLife::Gone)
    }

    /// A thread of the engine ended: what it owned will never finish.
    fn any_thread_gone(&self) -> bool {
        self.workers
            .iter()
            .chain(&self.openers)
            .any(|life| *life == WorkerLife::Gone)
    }

    fn worker_runs(&self, index: usize) -> bool {
        self.workers.get(index) == Some(&WorkerLife::Alive)
    }
}

/// The player's engine. Cheap to share; dropping the last handle stops
/// the workers.
pub struct Engine {
    shared: Arc<Shared>,
    /// The workers that started, by index.
    live: Vec<usize>,
}

impl Engine {
    /// An engine with `workers` threads (at least one) and `budget` bytes
    /// for stores and sources together.
    pub fn new(workers: usize, budget: usize) -> Self {
        Self::start(workers, budget, &|name, body| {
            crate::thread_guard::spawn_guarded(name, body).map(drop)
        })
    }

    /// [`Self::new`], starting its threads with `spawn`.
    pub(super) fn start(workers: usize, budget: usize, spawn: &Spawn) -> Self {
        let workers = workers.max(1);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                clips: HashMap::new(),
                rendered: Vec::new(),
                closed: vec![Vec::new(); workers],
                freed: Vec::new(),
                stop: false,
                workers: vec![WorkerLife::Alive; workers],
                openers: vec![WorkerLife::Alive; workers],
                budget,
                store_bytes: 0,
                stats: EngineStats::default(),
                served: 0,
                opened: 0,
                frames_in_a_row: vec![0; workers],
            }),
            work: Condvar::new(),
            drained: Condvar::new(),
            waker: Mutex::new(None),
        });
        let mut live = Vec::new();
        for index in 0..workers {
            let opener = shared.clone();
            let end = WorkerEnd(shared.clone(), Thread::Opener(index));
            let spawned = spawn(
                format!("quill-sticker-open-{index}"),
                Box::new(move || {
                    let _end = end;
                    super::opener::run(index, &opener)
                }),
            );
            drop(spawned);
            let worker = shared.clone();
            let end = WorkerEnd(shared.clone(), Thread::Draw(index));
            let spawned = spawn(
                format!("quill-sticker-{index}"),
                Box::new(move || {
                    let _end = end;
                    super::worker::run(index, &worker)
                }),
            );
            if spawned.is_ok() {
                live.push(index);
            }
        }
        Self { shared, live }
    }

    /// Worker threads for this machine: three with eight or more cores,
    /// else two.
    pub fn default_workers() -> usize {
        match std::thread::available_parallelism() {
            Ok(cores) if cores.get() >= 8 => 3,
            _ => 2,
        }
    }

    #[cfg(test)]
    pub(super) fn shared(&self) -> &Shared {
        &self.shared
    }

    /// Called (on a worker thread) whenever frames are ready or a clip
    /// opened or failed.
    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        *lock_or_recover(&self.shared.waker) = Some(waker);
    }

    /// Opens `key` from `origin` unless it is open.
    pub fn open(&self, key: ClipKey, origin: Origin) {
        let mut state = lock_or_recover(&self.shared.state);
        if let Some(clip) = state.clips.get_mut(&key) {
            clip.used = Instant::now();
            return;
        }
        let Some(worker) = self
            .live
            .iter()
            .copied()
            .filter(|index| state.worker_runs(*index))
            .min_by_key(|index| {
                state
                    .clips
                    .values()
                    .filter(|clip| clip.worker == *index)
                    .count()
            })
        else {
            // No worker runs: left unopened, the clip reads as failed
            // and its views rest.
            return;
        };
        let store_only = matches!(origin, Origin::Decoded(_));
        state.opened += 1;
        let id = state.opened;
        state.clips.insert(
            key,
            Clip {
                id,
                worker,
                stage: Stage::Waiting(origin),
                store: Store::default(),
                store_only,
                source_bytes: 0,
                // Its first frame, for the still a view waits on.
                wanted: VecDeque::from([0]),
                used: Instant::now(),
                served: 0,
                cancel: Cancel::default(),
                draw_cost: DrawCost::default(),
                coarse: false,
            },
        );
        drop(state);
        self.shared.work.notify_all();
    }

    /// The state of `key`, if it is open.
    pub fn state(&self, key: &ClipKey) -> Option<ClipView> {
        lock_or_recover(&self.shared.state)
            .clips
            .get(key)
            .map(|clip| clip.stage.state())
    }

    /// Whether `key` plays only at its file's own rate (its frames draw
    /// too slowly for the fine grid).
    pub fn coarse(&self, key: &ClipKey) -> bool {
        lock_or_recover(&self.shared.state)
            .clips
            .get(key)
            .is_some_and(|clip| clip.coarse)
    }

    /// The opened clip's frames, if it opened.
    pub fn info(&self, key: &ClipKey) -> Option<ClipInfo> {
        match self.state(key)? {
            ClipView::Ready(info) => Some(info),
            _ => None,
        }
    }

    /// Ask for frames of `key`, soonest first, in place of what was asked
    /// before. Frames drawn but not taken yet are not asked again.
    pub fn want(&self, key: &ClipKey, frames: &[u32]) {
        let mut state = lock_or_recover(&self.shared.state);
        let State {
            clips, rendered, ..
        } = &mut *state;
        let Some(clip) = clips.get_mut(key) else {
            return;
        };
        clip.used = Instant::now();
        clip.wanted.clear();
        if clip.stage.failed() {
            return;
        }
        for index in frames.iter().copied() {
            let pending = clip.stage.drawing() == Some(index)
                || rendered
                    .iter()
                    .any(|frame| frame.key == *key && frame.index == index);
            if !pending && !clip.wanted.contains(&index) && clip.wanted.len() < MAX_WANTED {
                clip.wanted.push_back(index);
            }
        }
        let work = !clip.wanted.is_empty() && !clip.stage.busy();
        drop(state);
        if work {
            self.shared.work.notify_all();
        }
    }

    /// Blocks until the workers have nothing to do (every clip opened and no
    /// frame asked for or being drawn), or one of them ended.
    pub fn wait_idle(&self) {
        let mut state = lock_or_recover(&self.shared.state);
        while !state.any_thread_gone() && !state.idle() {
            state = self
                .shared
                .drained
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Mark `key` as shown now, so its store is kept.
    pub fn touch(&self, key: &ClipKey) {
        if let Some(clip) = lock_or_recover(&self.shared.state).clips.get_mut(key) {
            clip.used = Instant::now();
        }
    }

    /// Moves `key`'s last showing back past [`ON_SCREEN`], as if it left
    /// the screen that long ago.
    #[cfg(test)]
    pub(super) fn left_screen(&self, key: &ClipKey) {
        if let Some(clip) = lock_or_recover(&self.shared.state).clips.get_mut(key) {
            clip.used = clip.used.checked_sub(ON_SCREEN).unwrap_or(clip.used);
        }
    }

    /// The frames drawn since the last call.
    pub fn take_rendered(&self) -> Vec<Rendered> {
        std::mem::take(&mut lock_or_recover(&self.shared.state).rendered)
    }

    /// Closes `key`: its worker drops the source, its store goes.
    pub fn close(&self, key: &ClipKey) {
        let mut state = lock_or_recover(&self.shared.state);
        state.close(key);
        drop(state);
        self.shared.work.notify_all();
    }

    /// The open clips, least recently used first.
    pub fn open_clips(&self) -> Vec<(ClipKey, Instant)> {
        let mut clips: Vec<(ClipKey, Instant)> = lock_or_recover(&self.shared.state)
            .clips
            .iter()
            .map(|(key, clip)| (*key, clip.used))
            .collect();
        clips.sort_by_key(|(_, used)| *used);
        clips
    }

    pub fn stats(&self) -> EngineStats {
        let state = lock_or_recover(&self.shared.state);
        let mut stats = state.stats;
        stats.store_bytes = state.store_bytes;
        stats.source_bytes = state.clips.values().map(|clip| clip.source_bytes).sum();
        stats.clips = state.clips.len();
        stats.coarse = state.clips.values().filter(|clip| clip.coarse).count();
        stats
    }

    /// Bytes held by stores and sources against the budget.
    pub fn held_bytes(&self) -> usize {
        let stats = self.stats();
        stats.store_bytes.saturating_add(stats.source_bytes)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let mut state = lock_or_recover(&self.shared.state);
        state.stop = true;
        let keys: Vec<ClipKey> = state.clips.keys().copied().collect();
        for key in keys {
            state.close(&key);
        }
        drop(state);
        self.shared.work.notify_all();
    }
}

impl State {
    /// `key`'s clip, if it is still the opening `id` names.
    pub(super) fn clip_mut(&mut self, key: &ClipKey, id: u64) -> Option<&mut Clip> {
        self.clips.get_mut(key).filter(|clip| clip.id == id)
    }

    fn idle(&self) -> bool {
        self.clips.values().all(|clip| {
            !matches!(clip.stage, Stage::Waiting(_)) && !clip.stage.busy() && clip.wanted.is_empty()
        })
    }

    pub(super) fn close(&mut self, key: &ClipKey) {
        let Some(clip) = self.clips.remove(key) else {
            return;
        };
        self.store_bytes = self.store_bytes.saturating_sub(clip.store.bytes());
        self.freed.push(clip.store);
        clip.cancel
            .flag
            .store(true, std::sync::atomic::Ordering::SeqCst);
        clip.cancel.child.cancel();
        self.rendered.retain(|frame| frame.key != *key);
        if let Some(closed) = self.closed.get_mut(clip.worker) {
            closed.push(*key);
        }
    }

    /// Bytes held against the budget.
    fn held(&self) -> usize {
        self.clips
            .values()
            .map(|clip| clip.source_bytes)
            .fold(self.store_bytes, usize::saturating_add)
    }

    /// Drop the stores of clips not shown lately, least recently shown
    /// first, until `adding` more bytes fit `keep`'s. False when what is
    /// left is all on screen.
    pub(super) fn make_room(&mut self, adding: usize, keep: &ClipKey) -> bool {
        let now = Instant::now();
        loop {
            if self.held().saturating_add(adding) <= self.budget {
                return true;
            }
            let victim = self
                .clips
                .iter()
                .filter(|(key, clip)| {
                    *key != keep
                        && !clip.stage.busy()
                        && clip.store.bytes() > 0
                        && now.saturating_duration_since(clip.used) >= ON_SCREEN
                })
                .min_by_key(|(_, clip)| clip.used)
                .map(|(key, clip)| (*key, clip.store_only));
            let Some((key, store_only)) = victim else {
                return false;
            };
            self.stats.evicted += 1;
            if store_only {
                self.close(&key);
            } else if let Some(clip) = self.clips.get_mut(&key) {
                let store = std::mem::take(&mut clip.store);
                self.store_bytes = self.store_bytes.saturating_sub(store.bytes());
                self.freed.push(store);
            }
        }
    }

    /// Stores `packed` as `key`'s frame `index` if it fits the budget.
    pub(super) fn store(&mut self, key: &ClipKey, index: u32, packed: &[u8]) {
        if !self.clips.contains_key(key) || !self.make_room(packed.len(), key) {
            return;
        }
        let Some(clip) = self.clips.get_mut(key) else {
            return;
        };
        let before = clip.store.bytes();
        clip.store.insert(index, packed);
        let added = clip.store.bytes().saturating_sub(before);
        self.store_bytes = self.store_bytes.saturating_add(added);
    }

    /// Gives a clip decoded up front its frames, `store`: they are its
    /// source, so they go in whatever the budget.
    pub(super) fn install(&mut self, key: &ClipKey, store: Store) {
        self.make_room(store.bytes(), key);
        let Some(clip) = self.clips.get_mut(key) else {
            self.freed.push(store);
            return;
        };
        self.store_bytes = self.store_bytes.saturating_add(store.bytes());
        let old = std::mem::replace(&mut clip.store, store);
        if old.bytes() > 0 {
            self.store_bytes = self.store_bytes.saturating_sub(old.bytes());
            self.freed.push(old);
        }
    }

    /// The next job for worker `me`: the soonest frame of its clip served
    /// longest ago, else a TGS clip to open (any clip when no opener
    /// started). A clip waiting to open goes first once
    /// [`FRAMES_BEFORE_OPEN`] frames went before it.
    pub(super) fn next_job(&mut self, me: usize) -> Option<Job> {
        let workers_decode = self.workers_decode();
        let opening = self.clips.iter().find_map(|(key, clip)| {
            let own = match &clip.stage {
                Stage::Waiting(Origin::Lottie(_)) => true,
                Stage::Waiting(Origin::Decoded(_)) => workers_decode,
                _ => false,
            };
            (clip.worker == me && own).then_some(*key)
        });
        let in_a_row = self.frames_in_a_row.get(me).copied().unwrap_or(0);
        let frames_first = opening.is_none() || in_a_row < FRAMES_BEFORE_OPEN;
        let job = frames_first.then(|| self.next_frame(me)).flatten();
        if let Some(count) = self.frames_in_a_row.get_mut(me) {
            *count = match (&job, opening) {
                (Some(_), Some(_)) => count.saturating_add(1),
                _ => 0,
            };
        }
        if job.is_some() {
            return job;
        }
        let key = opening?;
        let clip = self.clips.get_mut(&key)?;
        let id = clip.id;
        let Stage::Waiting(origin) = std::mem::replace(
            &mut clip.stage,
            Stage::Decoding {
                by: Taking::worker(me),
            },
        ) else {
            return None;
        };
        match origin {
            Origin::Lottie(path) => Some(Job::Open {
                key,
                id,
                path,
                taking: Taking::worker(me),
            }),
            Origin::Decoded(decode) => Some(Job::Decode {
                key,
                id,
                taking: Taking::worker(me),
                decode,
                cancel: clip.cancel.clone(),
            }),
        }
    }

    /// The soonest frame worker `me` has to draw, of its clip served
    /// longest ago.
    fn next_frame(&mut self, me: usize) -> Option<Job> {
        let key = self
            .clips
            .iter()
            .filter(|(_, clip)| {
                clip.worker == me
                    && !clip.wanted.is_empty()
                    && matches!(clip.stage, Stage::Ready(_))
            })
            .min_by_key(|(_, clip)| clip.served)
            .map(|(key, _)| *key)?;
        self.served += 1;
        let served = self.served;
        let clip = self.clips.get_mut(&key)?;
        let index = clip.wanted.pop_front()?;
        let Stage::Ready(open) = clip.stage else {
            return None;
        };
        clip.stage = Stage::Drawing { open, index };
        clip.served = served;
        let stored = clip.store.get(index);
        Some(Job::Frame {
            key,
            id: clip.id,
            index,
            stored,
        })
    }

    /// The next clip for an opener to decode, with its id and what stops
    /// it.
    pub(super) fn next_decode(
        &mut self,
        opener: usize,
    ) -> Option<(ClipKey, u64, DecodeAll, Cancel, Taking)> {
        if self.workers_decode() {
            return None;
        }
        let (key, clip) = self
            .clips
            .iter_mut()
            .find(|(_, clip)| matches!(clip.stage, Stage::Waiting(Origin::Decoded(_))))?;
        let Stage::Waiting(Origin::Decoded(decode)) = std::mem::replace(
            &mut clip.stage,
            Stage::Decoding {
                by: Taking::opener(opener),
            },
        ) else {
            return None;
        };
        Some((
            *key,
            clip.id,
            decode,
            clip.cancel.clone(),
            Taking::opener(opener),
        ))
    }
}
