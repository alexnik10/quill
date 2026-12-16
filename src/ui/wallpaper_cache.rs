//! Rendered wallpapers: one image per (wallpaper, pixel size), made on a
//! worker thread and painted as a single quad (tdesktop `ChatTheme::
//! backgroundState` / `CacheBackground`).
//!
//! - A canvas asks for its wallpaper at the device-pixel size of what the
//!   wallpaper is fitted to ([`Fit`]): the whole window for a chat's
//!   wallpaper, whatever part of it the canvas shows, so the bars, the
//!   composer and the columns around a history never move or rescale it.
//!   A ready image paints 1:1; otherwise the image that area showed last
//!   paints stretched (tdesktop does the same while it re-caches after a
//!   resize) and the frame clock is asked for another frame until the new
//!   one arrives.
//! - Each area is a *slot* (the history of one window, the preview, a
//!   thumbnail). A new request for a slot replaces its queued one, and a
//!   resize waits [`SETTLE`] for the size to stop changing, so a window
//!   drag renders once at the end, not on every frame.
//! - Images stay under a byte budget; evicted ones are retired from the
//!   sprite atlas through `image_budget`. Painting a ready image does no
//!   pixel work and allocates no pixels.
//! - Once Quill is idle, [`release_unshown`] drops the images no area
//!   shows any more: each window size a resize went through (a full
//!   history picture each), a wallpaper since turned or changed, a closed
//!   dialog's thumbnails, a closed chat window's history.
#![deny(clippy::indexing_slicing)]

use super::image_budget;
use super::wallpaper::Wallpaper;
use super::wallpaper_board::{Board, Job};
use super::wallpaper_source::{Picture, Rendered, Sources};
use gpui_kit::*;
use quill::clock::Instant;
use quill::locks::LockExt;
use smallvec::SmallVec;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

/// How long a resized area's size must hold before it re-renders.
const SETTLE: Duration = Duration::from_millis(150);
/// How long a fill shown alone (its pattern could not be read) is kept
/// before the pattern is read again.
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// Rendered images kept (a 1200 x 900 area at 2x is about 17 MB).
const BUDGET_BYTES: usize = 64 << 20;
/// A turned freeform gradient crossfades in (tdesktop
/// `kBackgroundFadeDuration`).
const FADE: Duration = Duration::from_millis(200);

/// Which area a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    /// The history of one window (the canvas adds the window id). The
    /// entity re-renders when a crossfade starts.
    History(EntityId),
    /// The window's own backdrop under the Floating cards (the canvas adds
    /// the window id). It is shown however far past the budget it goes:
    /// a window-wide picture on a large display can pass it alone.
    Window(EntityId),
    /// The wallpaper preview in a dialog (the canvas adds the window id).
    Preview,
    /// A gallery thumbnail: fixed size, never replaced or delayed.
    Thumb,
}

impl Slot {
    /// What this area's wallpaper is fitted to.
    fn fit(self) -> Fit {
        match self {
            Slot::History(_) | Slot::Window(_) => Fit::Window,
            Slot::Preview | Slot::Thumb => Fit::Area,
        }
    }
}

/// The rectangle a wallpaper is fitted to: a photo's cover crop, a
/// pattern's tile size and a gradient's spread all follow its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    /// The whole window. A chat's wallpaper stays put whatever its chat
    /// puts around the history (a pinned bar, a taller composer, a join
    /// button, a bot keyboard), whatever the columns beside it do (the
    /// chat list's width, the info panel, the drawer), and in Classic and
    /// Floating alike: only the window's own size changes it (tdesktop
    /// fits it to the window's body, `SectionWidget::PaintBackground`).
    Window,
    /// The area itself: a preview or a thumbnail in a dialog.
    Area,
}

impl Fit {
    /// Where the wallpaper is laid out for an area at `area` in a window
    /// whose content is `viewport` (window coordinates); the area shows
    /// its part of it.
    pub(super) fn stage(self, area: Bounds<Pixels>, viewport: Size<Pixels>) -> Bounds<Pixels> {
        match self {
            Fit::Window => Bounds::new(Point::default(), viewport),
            Fit::Area => area,
        }
    }

    /// What the budget may retire of a picture shown at this fit: a
    /// window-wide one stays while shown, as two windows' pictures can
    /// pass the budget together and would retire each other on every
    /// paint.
    fn keep(self) -> Keep {
        match self {
            Fit::Window => Keep::Shown,
            Fit::Area => Keep::Budget,
        }
    }
}

/// The cache key of `wallpaper` at `width` x `height` pixels.
pub(super) fn image_key(wallpaper: &Wallpaper, width: u32, height: u32) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    wallpaper.hash(&mut hasher);
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    hasher.finish()
}

struct Shared {
    board: Mutex<Board>,
    wake: Condvar,
    /// The worker thread started; if it could not, images render on the
    /// calling thread instead of never arriving.
    threaded: bool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| {
        let threaded = quill::thread_guard::spawn_guarded("quill-wallpaper", worker).is_ok();
        Shared {
            board: Mutex::new(Board::default()),
            wake: Condvar::new(),
            threaded,
        }
    })
}

thread_local! {
    /// Sources for the no-thread fallback.
    static INLINE_SOURCES: RefCell<Sources> = RefCell::new(Sources::default());
}

/// One render where a panic is a wallpaper that cannot be drawn (`None`),
/// on the worker and on the inline fallback alike.
fn render_guarded(render: impl FnOnce() -> Option<Rendered>) -> Option<Rendered> {
    quill::thread_guard::ffi_boundary(None, render)
}

fn worker() {
    let shared = shared();
    let mut sources = Sources::default();
    let mut last_trim = 0u64;
    loop {
        let mut needs_trim = false;
        let job = {
            let mut board = shared.board.lock_or_recover();
            loop {
                let trim_gen = board.trim_generation();
                if trim_gen != last_trim {
                    last_trim = trim_gen;
                    needs_trim = true;
                    break None;
                }
                match board.next(Instant::now()) {
                    Ok(job) => break Some(job),
                    Err(Some(wait)) => {
                        board = shared
                            .wake
                            .wait_timeout(board, wait)
                            .unwrap_or_else(|e| e.into_inner())
                            .0;
                    }
                    Err(None) => {
                        board = shared.wake.wait(board).unwrap_or_else(|e| e.into_inner());
                    }
                }
            }
        };
        if needs_trim {
            sources.clear_decoded();
            continue;
        }
        let Some(job) = job else {
            continue;
        };
        // Screenshot demos can hold every render, to capture what an area
        // shows while its picture is still being made.
        #[cfg(feature = "demo-capture")]
        if std::env::var_os("QUILL_DEMO_WALLPAPER_HOLD").is_some() {
            continue;
        }
        // A render that panics (a malformed photo or pattern) is a wallpaper
        // that cannot be drawn: the job still finishes, and the worker
        // goes on with the next one. A dead worker would leave every
        // wallpaper pending, asking for a frame forever.
        let result = render_guarded(|| sources.render(&job.wallpaper, job.width, job.height));
        shared
            .board
            .lock_or_recover()
            .finish(job.slot, job.key, result);
    }
}

/// A rendered wallpaper ready to paint.
#[derive(Clone)]
pub(super) struct Composite {
    image: Arc<RenderImage>,
    /// The stage it was made for and where the image sits on it, in
    /// device pixels.
    area: (u32, u32),
    at: (i32, i32),
    size: (u32, u32),
}

impl Composite {
    /// Where the image goes when the wallpaper is laid out over `stage`
    /// (stretched when the stage has since changed size).
    fn image_bounds(&self, stage: Bounds<Pixels>) -> Bounds<Pixels> {
        let sx = stage.size.width / self.area.0.max(1) as f32;
        let sy = stage.size.height / self.area.1.max(1) as f32;
        Bounds::new(
            point(
                stage.origin.x + sx * self.at.0 as f32,
                stage.origin.y + sy * self.at.1 as f32,
            ),
            size(sx * self.size.0 as f32, sy * self.size.1 as f32),
        )
    }
}

/// One image made, by key: `None` for a wallpaper that cannot be drawn.
struct Entry {
    key: u64,
    composite: Option<Composite>,
    bytes: usize,
    /// For a picture made without its pattern: when to make it again.
    retry_at: Option<Instant>,
    /// When and where it was last asked for to paint.
    painted: image_budget::PaintStamp,
    /// The windows it was painted in (`painted` counts the main window's
    /// frames only).
    windows: SmallVec<[WindowId; 1]>,
}

impl Entry {
    fn paint_in(&mut self, window: WindowId) {
        self.painted = image_budget::paint_stamp();
        if !self.windows.contains(&window) {
            self.windows.push(window);
        }
    }
}

/// Images made so far (UI thread).
#[derive(Default)]
struct Cache {
    /// Oldest first.
    entries: VecDeque<Entry>,
    bytes: usize,
    /// What each slot showed last (painted stretched while its next size
    /// renders, if it is still cached).
    shown: HashMap<u64, Shown>,
}

/// One slot's last picture.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shown {
    key: u64,
    /// The wallpaper whatever its rotation.
    identity: u64,
    area: (u32, u32),
    window: WindowId,
    keep: Keep,
}

/// What the budget may retire of a picture a slot shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// It goes in age order like any other (a preview's).
    Budget,
    /// It stays while shown (a window-wide picture).
    Shown,
}

/// A crossfade from the pictures a wallpaper showed before it turned: one
/// per window showing it (each made for that window's size).
struct Fade {
    from: SmallVec<[(WindowId, Composite); 1]>,
    start: Instant,
}

impl Fade {
    fn new(start: Instant) -> Self {
        Self {
            from: SmallVec::new(),
            start,
        }
    }

    /// `window`'s old picture (a window that showed the wallpaper before
    /// has its own).
    fn set(&mut self, window: WindowId, picture: Composite) {
        match self.from.iter_mut().find(|(w, _)| *w == window) {
            Some(slot) => slot.1 = picture,
            None => self.from.push((window, picture)),
        }
    }
}

impl Cache {
    /// The image for `key`, to paint now in `window`.
    fn get(&mut self, key: u64, window: WindowId) -> Option<Option<Composite>> {
        self.get_at(key, window, Instant::now())
    }

    /// [`Self::get`] at `now`: a picture whose retry time has come is gone,
    /// so it is made again.
    fn get_at(&mut self, key: u64, window: WindowId, now: Instant) -> Option<Option<Composite>> {
        let at = self.entries.iter().position(|e| e.key == key)?;
        let mut entry = self.entries.remove(at)?;
        if entry.retry_at.is_some_and(|retry| now >= retry) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
            image_budget::retire_all(entry.composite.map(|c| c.image));
            return None;
        }
        entry.paint_in(window);
        let value = entry.composite.clone();
        self.entries.push_back(entry);
        Some(value)
    }

    /// The image for `key`, if made, to paint now in `window`; its place
    /// in the order stays.
    fn peek(&mut self, key: u64, window: WindowId) -> Option<Composite> {
        let entry = self.entries.iter_mut().find(|e| e.key == key)?;
        entry.paint_in(window);
        entry.composite.clone()
    }

    #[cfg(test)]
    fn insert(&mut self, key: u64, composite: Option<Composite>, window: WindowId) {
        self.insert_until(key, composite, window, None);
    }

    fn insert_until(
        &mut self,
        key: u64,
        composite: Option<Composite>,
        window: WindowId,
        retry_at: Option<Instant>,
    ) {
        let bytes = composite.as_ref().map_or(0, |c| {
            let sz = c.image.size(0);
            (sz.width.0.max(0) as usize)
                .saturating_mul(sz.height.0.max(0) as usize)
                .saturating_mul(4)
        });
        self.entries.push_back(Entry {
            key,
            composite,
            bytes,
            retry_at,
            painted: image_budget::paint_stamp(),
            windows: SmallVec::from_buf([window]),
        });
        self.bytes += bytes;
        // Images on screen are looked up on every paint, so they sit at
        // the back; the newest one always stays, and so do pictures that
        // may still be on screen (the gallery's thumbnails, a preview, a
        // cached slice's) and each window's backdrop while shown: a large
        // window's backdrop (or two windows') can pass the budget alone,
        // and retiring on-screen thumbnails would thrash and blink the
        // wallpaper gallery every frame. Off-screen pictures go in age
        // order, and pictures of closed windows go in `take_unshown`.
        let kept: HashSet<u64> = self
            .shown
            .values()
            .filter(|s| s.keep == Keep::Shown)
            .map(|s| s.key)
            .collect();
        let mut retired = Vec::new();
        let mut at = 0;
        while self.bytes > BUDGET_BYTES && at + 1 < self.entries.len() {
            if self
                .entries
                .get(at)
                .is_some_and(|e| kept.contains(&e.key) || image_budget::may_still_show(e.painted))
            {
                at += 1;
                continue;
            }
            if let Some(old) = self.entries.remove(at) {
                self.bytes = self.bytes.saturating_sub(old.bytes);
                retired.extend(old.composite.map(|c| c.image));
            }
        }
        image_budget::retire_all(retired);
    }

    /// Take out the images no slot shows and no frame can still show, of
    /// those only `main` (or windows since closed) painted: frames are
    /// counted in the main window only, so another open window may still
    /// show anything it painted. A slot's current picture stays; slots of
    /// closed windows are forgotten.
    fn take_unshown(&mut self, main: WindowId, open: &[WindowId]) -> Vec<Arc<RenderImage>> {
        self.shown.retain(|_, s| open.contains(&s.window));
        let shown: HashSet<u64> = self.shown.values().map(|s| s.key).collect();
        let only_main = |e: &Entry| e.windows.iter().all(|w| *w == main || !open.contains(w));
        let (keep, gone): (VecDeque<Entry>, VecDeque<Entry>) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|e| {
                shown.contains(&e.key) || !only_main(e) || image_budget::may_still_show(e.painted)
            });
        self.entries = keep;
        self.bytes = self.entries.iter().map(|e| e.bytes).sum();
        for entry in &self.entries {
            if let Some(composite) = &entry.composite {
                composite.image.release_pixels();
            }
        }
        gone.into_iter()
            .filter_map(|e| e.composite.map(|c| c.image))
            .collect()
    }
}

/// Drop `key` from the UI cache so an atlas-miss after CPU pixel release
/// (e.g. a second window or device reset) re-renders cleanly on the next frame.
fn evict_key(key: u64) {
    CACHE.with(|cache| {
        let Ok(mut cache) = cache.try_borrow_mut() else {
            return;
        };
        if let Some(pos) = cache.entries.iter().position(|e| e.key == key)
            && let Some(entry) = cache.entries.remove(pos)
        {
            cache.bytes = cache.bytes.saturating_sub(entry.bytes);
        }
    });
}

/// Quill went idle: drop the pictures no area shows any more (they render
/// again if asked for). Runs between frames, so they leave every window's
/// atlas now; one a crossfade still holds is retired instead. Also release
/// any remaining CPU pixel buffers on kept composites and ask the worker thread
/// to clear decoded photo and mask caches.
pub(super) fn release_unshown(main: WindowId, cx: &mut App) {
    end_finished_fades();
    if let Some(shared) = SHARED.get() {
        shared.board.lock_or_recover().request_trim();
        shared.wake.notify_one();
    }
    INLINE_SOURCES.with(|sources| {
        if let Ok(mut sources) = sources.try_borrow_mut() {
            sources.clear_decoded();
        }
    });
    FADES.with(|fades| {
        if let Ok(fades) = fades.try_borrow() {
            for fade in fades.values() {
                for (_, composite) in &fade.from {
                    composite.image.release_pixels();
                }
            }
        }
    });
    let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
    let gone = CACHE.with(|cache| {
        cache
            .try_borrow_mut()
            .map(|mut cache| cache.take_unshown(main, &open))
            .unwrap_or_default()
    });
    if super::frame_clock::trace_ticks() && !gone.is_empty() {
        let bytes: usize = gone
            .iter()
            .map(|image| {
                let sz = image.size(0);
                (sz.width.0.max(0) as usize)
                    .saturating_mul(sz.height.0.max(0) as usize)
                    .saturating_mul(4)
            })
            .sum();
        eprintln!(
            "wallpaper idle release: {} pictures, {:.1} MB",
            gone.len(),
            bytes as f64 / 1048576.0
        );
    }
    let (held, unheld): (Vec<_>, Vec<_>) = gone
        .into_iter()
        .partition(|image| Arc::strong_count(image) > 1);
    image_budget::retire_all(held);
    for image in unheld {
        cx.drop_image(image, None);
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
    /// Running crossfades by wallpaper identity.
    static FADES: RefCell<HashMap<u64, Fade>> = RefCell::new(HashMap::new());
}

/// Record that `slot` now shows `shown`. When only the rotation changed
/// (same wallpaper, same size) and motion is allowed, a crossfade from the
/// previous picture starts: this frame keeps the previous picture, and the
/// caller re-renders so the overlay appears. Returns what to paint and
/// whether a fade started.
fn settle(
    cache: &mut Cache,
    slot: u64,
    shown: Shown,
    composite: Option<Composite>,
) -> (Option<Composite>, bool) {
    // A window paints either its History or its Window seat, never both:
    // switching chrome replaces the previous backdrop slot instead of
    // pinning both window-sized textures forever.
    if shown.keep == Keep::Shown {
        cache.shown.retain(|&other_slot, other| {
            other_slot == slot || other.keep != Keep::Shown || other.window != shown.window
        });
    }
    let previous = cache.shown.insert(slot, shown);
    if let Some(previous) = previous
        && previous.key != shown.key
        && previous.identity == shown.identity
        && previous.area == shown.area
        && !quill::power_saving::reduce_motion_now()
        && let Some(from) = cache.peek(previous.key, shown.window)
    {
        FADES.with(|f| {
            let Ok(mut fades) = f.try_borrow_mut() else {
                return;
            };
            let now = Instant::now();
            let fade = fades
                .entry(shown.identity)
                .or_insert_with(|| Fade::new(now));
            if fade_opacity(fade.start.elapsed()).is_none() {
                *fade = Fade::new(now);
            }
            fade.set(shown.window, from.clone());
        });
        return (Some(from), true);
    }
    (composite, false)
}

/// Forget the crossfades that are over. `fade_layer` ends one only when
/// its wallpaper draws again, so leaving the chat within the fade kept
/// the old window-sized picture until that wallpaper showed again.
fn end_finished_fades() {
    FADES.with(|f| {
        if let Ok(mut fades) = f.try_borrow_mut() {
            fades.retain(|_, fade| fade_opacity(fade.start.elapsed()).is_some());
        }
    });
}

/// Opacity left of the old picture `elapsed` into a fade.
fn fade_opacity(elapsed: Duration) -> Option<f32> {
    (elapsed < FADE).then(|| 1.0 - elapsed.as_secs_f32() / FADE.as_secs_f32())
}

/// The fading-out picture over a wallpaper that just turned, or `None`
/// once the fade is over (render the history again while it runs).
pub(super) fn fade_layer(wallpaper: &Wallpaper) -> Option<AnyElement> {
    let identity = wallpaper.identity();
    let (from, opacity) = FADES.with(|f| {
        let mut fades = f.try_borrow_mut().ok()?;
        let fade = fades.get(&identity)?;
        match fade_opacity(fade.start.elapsed()) {
            Some(opacity) => Some((fade.from.clone(), opacity)),
            None => {
                fades.remove(&identity);
                None
            }
        }
    })?;
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .opacity(opacity)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        // Each window fades out from the picture made for
                        // its own size.
                        let id = window.window_handle().window_id();
                        let Some((_, from)) = from.iter().find(|(w, _)| *w == id) else {
                            return;
                        };
                        let stage = Fit::Window.stage(bounds, window.viewport_size());
                        let _ = window.paint_image(
                            bounds,
                            from.image_bounds(stage),
                            Corners::default(),
                            from.image.clone(),
                            0,
                            false,
                        );
                    },
                )
                .size_full(),
            )
            .into_any_element(),
    )
}

/// What a canvas paints this frame.
pub(super) struct Lookup {
    pub key: u64,
    pub composite: Option<Composite>,
    pub stage: LookStage,
}

/// Where a slot's picture is: settled, or why the canvas asks for another
/// frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LookStage {
    /// The picture is ready and was shown before.
    Settled,
    /// A newer image is on its way.
    Coming,
    /// The picture is new: one more frame lets the idle trim schedule.
    JustMade,
    /// A crossfade started: the history must render its overlay.
    FadeStarted,
}

impl Lookup {
    /// Ask for another frame.
    fn pending(&self) -> bool {
        self.stage != LookStage::Settled
    }

    fn fade_started(&self) -> bool {
        self.stage == LookStage::FadeStarted
    }
}

/// The image for `wallpaper` at `width` x `height` pixels in `slot`.
fn lookup(
    wallpaper: &Wallpaper,
    slot: u64,
    thumb: bool,
    (width, height): (u32, u32),
    window: WindowId,
    keep: Keep,
) -> Lookup {
    let key = image_key(wallpaper, width, height);
    let shown = Shown {
        key,
        identity: if thumb { key } else { wallpaper.identity() },
        area: (width, height),
        window,
        keep,
    };
    // `made`: the picture is new, which is activity for the idle trim
    // (`release_unshown`); one more frame lets `QuillApp::render`
    // schedule it.
    let ready = |cache: &mut Cache, composite: Option<Composite>, made: bool| {
        if made {
            image_budget::note_activity();
        }
        let (composite, fade_started) = if thumb {
            (composite, false)
        } else {
            settle(cache, slot, shown, composite)
        };
        let stage = if fade_started {
            LookStage::FadeStarted
        } else if made {
            LookStage::JustMade
        } else {
            LookStage::Settled
        };
        Lookup {
            key,
            composite,
            stage,
        }
    };
    CACHE.with(|cache| {
        let Ok(mut cache) = cache.try_borrow_mut() else {
            return Lookup {
                key,
                composite: None,
                stage: LookStage::Coming,
            };
        };
        if let Some(found) = cache.get(key, window) {
            return ready(&mut cache, found, false);
        }
        let shared = shared();
        if !shared.threaded {
            let rendered = render_guarded(|| {
                INLINE_SOURCES.with(|s| {
                    s.try_borrow_mut()
                        .ok()
                        .and_then(|mut sources| sources.render(wallpaper, width, height))
                })
            });
            let retry_at = retry_time(wallpaper, rendered.as_ref(), Instant::now());
            let composite = rendered.and_then(|r| to_composite(r, width, height));
            cache.insert_until(key, composite.clone(), window, retry_at);
            return ready(&mut cache, composite, true);
        }
        let mut board = shared.board.lock_or_recover();
        if let Some(result) = board.take_done(key) {
            drop(board);
            let retry_at = retry_time(wallpaper, result.as_ref(), Instant::now());
            let composite = result.and_then(|r| to_composite(r, width, height));
            cache.insert_until(key, composite.clone(), window, retry_at);
            return ready(&mut cache, composite, true);
        }
        // Thumbnails share a slot and never resize: no stale picture.
        let stale = if thumb {
            None
        } else {
            let last = cache.shown.get(&slot).copied();
            last.and_then(|last| Some((last.area, cache.peek(last.key, window)?)))
        };
        let not_before = render_after(
            stale.as_ref().map(|(area, _)| *area),
            shown.area,
            Instant::now(),
        );
        let stale = stale.map(|(_, picture)| picture);
        board.request(
            Job {
                key,
                slot,
                wallpaper: wallpaper.clone(),
                width,
                height,
                not_before,
            },
            !thumb,
        );
        drop(board);
        shared.wake.notify_one();
        Lookup {
            key,
            composite: stale,
            stage: LookStage::Coming,
        }
    })
}

/// When a slot's new picture may render, given the stage its stale
/// picture was made for: a resize waits for the size to hold [`SETTLE`]
/// (a window drag renders once, at the end); another wallpaper (the next
/// chat's, the other theme's) or the same one turned renders now.
fn render_after(stale: Option<(u32, u32)>, area: (u32, u32), now: Instant) -> Instant {
    match stale {
        Some(stale) if stale != area => now + SETTLE,
        Some(_) | None => now,
    }
}

/// When a picture that is not whole is made again: a fill shown without its
/// pattern, or nothing at all for a wallpaper that reads a file (a photo
/// TDLib was rewriting, a pattern that did not rasterise). A wallpaper of
/// colours alone has no file to wait for.
fn retry_time(wallpaper: &Wallpaper, rendered: Option<&Rendered>, now: Instant) -> Option<Instant> {
    let incomplete = match rendered {
        Some(r) => !r.is_whole(),
        None => matches!(
            wallpaper,
            Wallpaper::Pattern { .. } | Wallpaper::Image { .. }
        ),
    };
    incomplete.then(|| now + RETRY_AFTER)
}

fn to_composite(rendered: Rendered, width: u32, height: u32) -> Option<Composite> {
    let Picture {
        raster,
        x,
        y,
        display,
    } = rendered.into_picture();
    let buffer = image::RgbaImage::from_raw(raster.width, raster.height, raster.bgra)?;
    Some(Composite {
        image: Arc::new(RenderImage::new_releasable(smallvec::SmallVec::from_buf([
            image::Frame::new(buffer),
        ]))),
        area: (width, height),
        at: (x, y),
        size: display,
    })
}

/// The element that paints `wallpaper` over its parent's area. `on_area`
/// sees the area's bounds each frame (the history uses it to place
/// gradient bubbles).
pub(super) fn wallpaper_layer(
    wallpaper: Wallpaper,
    slot: Slot,
    on_area: Option<fn(Bounds<Pixels>, &Window)>,
) -> impl IntoElement {
    let fit = slot.fit();
    canvas(
        move |bounds, window, cx| {
            if let Some(on_area) = on_area {
                on_area(bounds, window);
            }
            let stage = fit.stage(bounds, window.viewport_size());
            let (width, height) = device_size(stage, window.scale_factor());
            // An area with nothing to show asks for no picture.
            let (shown_width, shown_height) = device_size(bounds, window.scale_factor());
            if width == 0 || height == 0 || shown_width == 0 || shown_height == 0 {
                return None;
            }
            let mut hasher = std::hash::DefaultHasher::new();
            slot.hash(&mut hasher);
            // A history and a preview are one per window: the same slot in
            // two windows must not replace each other's job.
            if let Slot::History(_) | Slot::Window(_) | Slot::Preview = slot {
                window
                    .window_handle()
                    .window_id()
                    .as_u64()
                    .hash(&mut hasher);
            }
            let found = lookup(
                &wallpaper,
                hasher.finish(),
                slot == Slot::Thumb,
                (width, height),
                window.window_handle().window_id(),
                fit.keep(),
            );
            if found.fade_started()
                && let Slot::History(entity) | Slot::Window(entity) = slot
            {
                cx.notify(entity);
            }
            let single_window = cx.windows().len() <= 1;
            Some((stage, found, single_window))
        },
        move |bounds, prepaint, window, _| {
            let Some((stage, lookup, single_window)) = prepaint else {
                return;
            };
            if let Some(composite) = &lookup.composite {
                let image_bounds = composite.image_bounds(stage);
                let visible = bounds.intersect(&image_bounds);
                match window.paint_image(
                    bounds,
                    image_bounds,
                    Corners::default(),
                    composite.image.clone(),
                    0,
                    false,
                ) {
                    Ok(()) => {
                        if single_window
                            && visible.size.width > Pixels::ZERO
                            && visible.size.height > Pixels::ZERO
                        {
                            composite.image.release_pixels();
                        }
                    }
                    Err(_) => {
                        evict_key(lookup.key);
                        window.request_animation_frame();
                    }
                }
            }
            if lookup.pending() {
                window.request_animation_frame();
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// `bounds` in device pixels at `scale`.
fn device_size(bounds: Bounds<Pixels>, scale: f32) -> (u32, u32) {
    let side = |logical: Pixels| (f32::from(logical) * scale).round().max(0.0) as u32;
    (side(bounds.size.width), side(bounds.size.height))
}

#[cfg(test)]
mod tests {
    use super::{Cache, Composite, RETRY_AFTER, Shown, image_key, render_guarded, retry_time};
    use crate::ui::image_budget::begin_frame;
    use crate::ui::wallpaper::Wallpaper;
    use crate::ui::wallpaper_board::{Board, Job};
    use gpui_kit::{RenderImage, WindowId};
    use quill::clock::Instant;
    use std::sync::Arc;
    use std::time::Duration;

    fn composite(width: u32) -> Composite {
        Composite {
            image: Arc::new(RenderImage::new(smallvec::SmallVec::from_buf([
                image::Frame::new(image::RgbaImage::new(width, 1)),
            ]))),
            area: (width, 1),
            at: (0, 0),
            size: (width, 1),
        }
    }

    const MAIN: u64 = 1;
    const CHAT: u64 = 2;

    fn window(id: u64) -> WindowId {
        WindowId::from(id)
    }

    /// What the idle release takes out, by picture width (= key), with
    /// `open` windows open.
    fn released(cache: &mut Cache, open: &[u64]) -> Vec<u32> {
        let open: Vec<WindowId> = open.iter().copied().map(window).collect();
        let mut gone: Vec<u32> = cache
            .take_unshown(window(MAIN), &open)
            .iter()
            .map(|image| image.size(0).width.0 as u32)
            .collect();
        gone.sort_unstable();
        gone
    }

    fn show(cache: &mut Cache, slot: u64, key: u64, in_window: u64) {
        show_kept(cache, slot, key, in_window, super::Keep::Budget);
    }

    fn show_kept(cache: &mut Cache, slot: u64, key: u64, in_window: u64, keep: super::Keep) {
        let shown = Shown {
            key,
            identity: 0,
            area: (key as u32, 1),
            window: window(in_window),
            keep,
        };
        cache.shown.insert(slot, shown);
    }

    #[test]
    fn a_picture_made_without_its_pattern_is_made_again_after_the_wait() {
        let mut cache = Cache::default();
        let start = Instant::now();
        let retry = Some(start + RETRY_AFTER);
        cache.insert_until(1, Some(composite(1)), window(MAIN), retry);
        assert!(cache.get_at(1, window(MAIN), start).is_some());
        assert!(cache.get_at(1, window(MAIN), start + RETRY_AFTER).is_none());
        assert!(cache.entries.is_empty() && cache.bytes == 0);
        // A complete picture has no deadline.
        cache.insert(2, Some(composite(2)), window(MAIN));
        assert!(
            cache
                .get_at(2, window(MAIN), start + RETRY_AFTER * 100)
                .is_some()
        );
    }

    #[test]
    fn a_wallpaper_whose_file_gave_nothing_is_tried_again_after_the_wait() {
        let now = Instant::now();
        let photo = Wallpaper::Image {
            path: "/nonexistent/quill-photo.jpg".into(),
            blurred: false,
            tiled: false,
        };
        assert_eq!(retry_time(&photo, None, now), Some(now + RETRY_AFTER));
        // The same photo, once drawn, is whole for good, and a wallpaper of
        // colours alone has no file to wait for.
        assert_eq!(retry_time(&Wallpaper::Solid(0x336699), None, now), None);
        let mut cache = Cache::default();
        cache.insert_until(1, None, window(MAIN), retry_time(&photo, None, now));
        assert!(cache.get_at(1, window(MAIN), now).is_some());
        assert!(cache.get_at(1, window(MAIN), now + RETRY_AFTER).is_none());
    }

    #[test]
    fn once_idle_only_what_a_slot_shows_stays() {
        let mut cache = Cache::default();
        // A window resized through three widths, then a closed dialog's
        // thumbnail; the history slot shows the last width.
        for key in 1..=4 {
            cache.insert(key, Some(composite(key as u32)), window(MAIN));
        }
        show(&mut cache, 7, 3, MAIN);
        begin_frame();
        begin_frame();

        assert_eq!(released(&mut cache, &[MAIN]), [1, 2, 4]);
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.bytes, 3 * 4);
        assert!(cache.get(3, window(MAIN)).is_some());
    }

    /// The budget never retires a picture a slot shows: two windows whose
    /// pictures together pass it both keep theirs, and a third picture no
    /// longer on screen is the one that goes.
    #[test]
    fn window_backdrops_outlive_the_budget() {
        use super::{BUDGET_BYTES, Keep};
        let mut cache = Cache::default();
        // Each picture is 0.4 of the budget (one row, 4 bytes a pixel).
        let width = (BUDGET_BYTES * 2 / 5 / 4) as u32;
        begin_frame();
        cache.insert(1, Some(composite(width)), window(MAIN));
        show_kept(&mut cache, 7, 1, MAIN, Keep::Shown);
        cache.insert(2, Some(composite(width + 1)), window(CHAT));
        show_kept(&mut cache, 8, 2, CHAT, Keep::Shown);
        cache.insert(3, Some(composite(width + 2)), window(MAIN));
        assert!(cache.get(1, window(MAIN)).is_some(), "the main window's");
        assert!(cache.get(2, window(CHAT)).is_some(), "the chat window's");
        // Key 3 left the screen; a fourth retires it while the shown two stay over budget.
        begin_frame();
        begin_frame();
        cache.insert(4, Some(composite(width + 3)), window(MAIN));
        let keys: Vec<u64> = cache.entries.iter().map(|e| e.key).collect();
        assert!(!keys.contains(&3), "{keys:?}");
        assert!(keys.contains(&1) && keys.contains(&2) && keys.contains(&4));
    }

    #[test]
    fn other_shown_pictures_go_in_age_order_past_the_budget() {
        use super::BUDGET_BYTES;
        let mut cache = Cache::default();
        let width = (BUDGET_BYTES * 2 / 5 / 4) as u32;
        begin_frame();
        cache.insert(1, Some(composite(width)), window(MAIN));
        show(&mut cache, 7, 1, MAIN);
        begin_frame();
        cache.insert(2, Some(composite(width + 1)), window(CHAT));
        show(&mut cache, 8, 2, CHAT);
        begin_frame();
        cache.insert(3, Some(composite(width + 2)), window(MAIN));
        let keys: Vec<u64> = cache.entries.iter().map(|e| e.key).collect();
        assert!(
            !keys.contains(&1),
            "the oldest goes once off screen: {keys:?}"
        );
        assert!(keys.contains(&3), "the newest stays");
    }

    /// A large window's backdrop (or two windows') can pass `BUDGET_BYTES`
    /// alone; the wallpaper gallery's thumbnails painted on screen must stay
    /// cached instead of evicting each other every frame and blinking.
    #[test]
    fn on_screen_thumbnails_survive_when_window_backdrops_pass_the_budget() {
        use super::{BUDGET_BYTES, Keep};
        let mut cache = Cache::default();
        let backdrop_width = (BUDGET_BYTES * 3 / 5 / 4) as u32;
        begin_frame();
        cache.insert(1, Some(composite(backdrop_width)), window(MAIN));
        show_kept(&mut cache, 7, 1, MAIN, Keep::Shown);
        cache.insert(2, Some(composite(backdrop_width + 1)), window(CHAT));
        show_kept(&mut cache, 8, 2, CHAT, Keep::Shown);
        assert!(
            cache.bytes > BUDGET_BYTES,
            "backdrops alone pass the budget"
        );

        // First batch of thumbnails lands on frame N.
        begin_frame();
        for key in 100..140 {
            cache.insert(key, Some(composite(128)), window(MAIN));
        }
        // Next frame: the rest of the gallery lands before all of the first
        // batch has been repainted (so it is still at `on_screen`).
        begin_frame();
        for key in 140..180 {
            cache.insert(key, Some(composite(128)), window(MAIN));
        }
        for key in 100..180 {
            assert!(
                cache.get(key, window(MAIN)).is_some(),
                "thumbnail {key} stayed cached while on screen"
            );
        }

        // Once the gallery closes (two frames pass without painting them),
        // the next insert retires the off-screen thumbnails.
        begin_frame();
        begin_frame();
        cache.insert(200, Some(composite(128)), window(MAIN));
        let keys: Vec<u64> = cache.entries.iter().map(|e| e.key).collect();
        assert!(keys.contains(&1) && keys.contains(&2), "backdrops stay");
        assert!(keys.contains(&200), "newest stays");
        assert!(
            (100..180).all(|k| !keys.contains(&k)),
            "off-screen thumbnails retired: {keys:?}"
        );
    }

    #[test]
    fn switching_window_backdrop_slot_releases_the_previous_seat() {
        use super::{Keep, settle};
        let mut cache = Cache::default();
        begin_frame();
        cache.insert(1, Some(composite(10)), window(MAIN));
        settle(
            &mut cache,
            100,
            Shown {
                key: 1,
                identity: 1,
                area: (10, 1),
                window: window(MAIN),
                keep: Keep::Shown,
            },
            None,
        );
        // Switching chrome in the same window settles the other seat's slot.
        begin_frame();
        begin_frame();
        cache.insert(2, Some(composite(20)), window(MAIN));
        settle(
            &mut cache,
            200,
            Shown {
                key: 2,
                identity: 2,
                area: (20, 1),
                window: window(MAIN),
                keep: Keep::Shown,
            },
            None,
        );
        assert_eq!(released(&mut cache, &[MAIN]), [10]);
        assert!(cache.get(2, window(MAIN)).is_some());
    }

    #[test]
    fn a_picture_painted_last_frame_stays() {
        let mut cache = Cache::default();
        begin_frame();
        cache.insert(1, Some(composite(1)), window(MAIN));
        assert!(released(&mut cache, &[MAIN]).is_empty());
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn what_another_open_window_painted_stays_until_it_closes() {
        let mut cache = Cache::default();
        // A thumbnail in a chat window, and that window's history.
        cache.insert(1, Some(composite(1)), window(CHAT));
        cache.insert(2, Some(composite(2)), window(CHAT));
        show(&mut cache, 8, 2, CHAT);
        begin_frame();
        begin_frame();
        assert!(released(&mut cache, &[MAIN, CHAT]).is_empty());

        // The chat window closed.
        assert_eq!(released(&mut cache, &[MAIN]), [1, 2]);
        assert!(cache.shown.is_empty());
    }

    fn job(key: u64, slot: u64, delay_ms: u64) -> Job {
        Job {
            key,
            slot,
            wallpaper: Wallpaper::Solid(0),
            width: 1,
            height: 1,
            not_before: Instant::now() + Duration::from_millis(delay_ms),
        }
    }

    #[test]
    fn fades_run_for_two_hundred_milliseconds() {
        use super::fade_opacity;
        assert_eq!(fade_opacity(Duration::ZERO), Some(1.0));
        let half = fade_opacity(Duration::from_millis(100)).unwrap();
        assert!((half - 0.5).abs() < 1e-3);
        assert_eq!(fade_opacity(Duration::from_millis(200)), None);
    }

    /// A crossfade cut short (the chat left within it) lets go of its
    /// picture at the idle release, which can then free it.
    #[test]
    fn the_idle_release_frees_a_picture_a_finished_fade_held() {
        use super::{FADES, Fade, end_finished_fades};
        let mut cache = Cache::default();
        let from = composite(1);
        cache.insert(1, Some(from.clone()), window(MAIN));
        let start = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("a second since boot");
        FADES.with(|f| {
            let mut fade = Fade::new(start);
            fade.set(window(MAIN), from);
            f.borrow_mut().insert(9, fade)
        });
        begin_frame();
        begin_frame();

        end_finished_fades();
        let gone = cache.take_unshown(window(MAIN), &[window(MAIN)]);
        assert_eq!(gone.len(), 1);
        assert_eq!(Arc::strong_count(&gone[0]), 1, "nothing else holds it");
        assert!(FADES.with(|f| f.borrow().is_empty()));
    }

    /// Two windows showing one wallpaper each fade out from the picture
    /// made for their own size.
    #[test]
    fn two_windows_fade_from_their_own_pictures() {
        use super::{FADES, settle};
        FADES.with(|f| f.borrow_mut().clear());
        let mut cache = Cache::default();
        let (main_old, chat_old) = (composite(1), composite(2));
        cache.insert(10, Some(main_old.clone()), window(MAIN));
        cache.insert(11, Some(chat_old.clone()), window(CHAT));
        let shown = |key, in_window| Shown {
            key,
            identity: 5,
            area: (10, 10),
            window: window(in_window),
            keep: super::Keep::Budget,
        };
        settle(&mut cache, 1, shown(10, MAIN), None);
        settle(&mut cache, 2, shown(11, CHAT), None);
        let main = settle(&mut cache, 1, shown(20, MAIN), None);
        let chat = settle(&mut cache, 2, shown(21, CHAT), None);
        if quill::power_saving::reduce_motion_now() {
            return;
        }
        assert!(main.1 && chat.1, "both windows start a fade");
        FADES.with(|f| {
            let fades = f.borrow();
            let fade = fades.get(&5).expect("one fade per wallpaper");
            assert_eq!(fade.from.len(), 2);
            for (id, old) in [(MAIN, &main_old), (CHAT, &chat_old)] {
                let picture = fade.from.iter().find(|(w, _)| *w == window(id));
                let (_, picture) = picture.expect("a picture per window");
                assert!(Arc::ptr_eq(&picture.image, &old.image));
            }
        });
        FADES.with(|f| f.borrow_mut().clear());
    }

    /// Chats whose bars leave their histories at other heights (a pinned
    /// bar, a taller composer) and a chat list at another width lay their
    /// wallpaper out over the same window-wide stage: one picture, and each
    /// wallpaper pixel at the same window point.
    #[test]
    fn a_chats_wallpaper_is_laid_out_over_the_window_whatever_its_area() {
        use super::{Fit, Slot, device_size};
        use gpui_kit::{Bounds, point, px, size};
        let viewport = size(px(1200.), px(800.));
        let plain = Bounds::new(point(px(320.), px(56.)), size(px(880.), px(690.)));
        let pinned = Bounds::new(point(px(360.), px(104.)), size(px(840.), px(600.)));
        let fit = Slot::History(gpui_kit::EntityId::from(1u64)).fit();
        let stage = fit.stage(plain, viewport);
        assert_eq!(stage, fit.stage(pinned, viewport));
        assert_eq!(device_size(stage, 2.0), (2400, 1600), "one picture");
        let picture = Composite {
            area: (2400, 1600),
            size: (2400, 1600),
            ..composite(1)
        };
        assert_eq!(
            picture.image_bounds(stage),
            Bounds::new(point(px(0.), px(0.)), viewport),
            "the same place in the window"
        );
        assert_eq!(Slot::Thumb.fit(), Fit::Area);
        assert_eq!(
            Fit::Area.stage(plain, viewport),
            plain,
            "a preview fits its box"
        );
    }

    /// Only a resize waits for its size to settle before the new picture
    /// renders: a chat with another wallpaper, or the same one turned,
    /// is drawn at once.
    #[test]
    fn only_a_resize_waits_to_render() {
        use super::{SETTLE, render_after};
        let now = Instant::now();
        assert_eq!(
            render_after(Some((800, 600)), (900, 600), now),
            now + SETTLE
        );
        assert_eq!(render_after(Some((800, 600)), (800, 600), now), now);
        assert_eq!(render_after(None, (800, 600), now), now);
    }

    #[test]
    fn keys_change_with_the_wallpaper_and_the_size() {
        let a = Wallpaper::Solid(1);
        assert_eq!(image_key(&a, 10, 10), image_key(&a, 10, 10));
        assert_ne!(image_key(&a, 10, 10), image_key(&a, 10, 11));
        assert_ne!(
            image_key(&a, 10, 10),
            image_key(&Wallpaper::Solid(2), 10, 10)
        );
    }

    #[test]
    fn a_slot_keeps_only_its_newest_request() {
        let mut board = Board::default();
        board.request(job(1, 7, 0), true);
        board.request(job(2, 7, 0), true);
        board.request(job(3, 8, 0), true);
        assert_eq!(board.queued(), 2);
        assert!(!board.wants(1));
        // Thumbnails do not replace each other.
        board.request(job(4, 9, 0), false);
        board.request(job(5, 9, 0), false);
        assert_eq!(board.queued(), 4);
        // The same key twice is one job.
        board.request(job(5, 9, 0), false);
        assert_eq!(board.queued(), 4);
    }

    #[test]
    fn superseded_renders_are_dropped_and_settling_jobs_wait() {
        let mut board = Board::default();
        board.request(job(1, 7, 0), true);
        let running = board.next(Instant::now()).ok().unwrap();
        assert_eq!(running.key, 1);
        // The window keeps resizing while key 1 renders.
        board.request(job(2, 7, 10_000), true);
        board.finish(7, 1, None);
        assert!(!board.has_done(&1), "nobody wants it any more");
        match board.next(Instant::now()) {
            Err(Some(wait)) => assert!(wait > Duration::from_secs(5)),
            _ => panic!("the resize has not settled"),
        }
        board.request(job(3, 8, 0), true);
        assert_eq!(board.next(Instant::now()).ok().unwrap().key, 3);
        board.finish(8, 3, None);
        assert!(board.has_done(&3));
    }

    #[test]
    fn a_result_its_slot_moved_past_is_dropped() {
        let mut board = Board::default();
        board.request(job(1, 7, 0), true);
        board.request(job(2, 9, 0), false);
        for _ in 0..2 {
            let running = board.next(Instant::now()).ok().unwrap();
            board.finish(running.slot, running.key, None);
        }
        assert!(board.has_done(&1));
        // The window is at a new size before a frame took key 1.
        board.request(job(3, 7, 0), true);
        assert!(!board.has_done(&1), "nobody will ask for it");
        // Thumbnails share a slot and never replace each other.
        board.request(job(4, 9, 0), false);
        assert!(board.has_done(&2));
    }

    /// A render that panics finishes its job as a wallpaper that cannot be
    /// drawn: the answer is there, so nothing waits (and asks for a frame)
    /// for it, and the worker is still alive for the next job.
    #[test]
    fn a_panicking_render_finishes_the_job_as_undrawable() {
        let now = Instant::now();
        let mut board = Board::default();
        board.request(
            Job {
                key: 7,
                slot: 1,
                wallpaper: Wallpaper::Solid(0x112233),
                width: 4,
                height: 4,
                not_before: now,
            },
            true,
        );
        let Ok(job) = board.next(now) else {
            panic!("the job is due");
        };
        let result = render_guarded(|| panic!("a malformed pattern"));
        assert!(result.is_none());
        board.finish(job.slot, job.key, result);
        assert!(board.done_slot(7) == Some(1));
    }

    #[test]
    fn board_keeps_a_full_gallery_and_evicts_only_the_oldest_done_past_cap() {
        use crate::ui::wallpaper_board::DONE_CAP;
        let mut board = Board::default();
        let total = DONE_CAP as u64 + 5;
        for key in 1..=total {
            board.request(job(key, 9, 0), false);
            let running = board.next(Instant::now()).ok().unwrap();
            assert_eq!(running.key, key);
            board.finish(running.slot, running.key, None);
        }
        // Only the 5 oldest finished entries were evicted; the newest DONE_CAP all stay.
        for key in 1..=5 {
            assert!(!board.has_done(&key), "oldest key {key} evicted");
        }
        for key in 6..=total {
            assert!(board.has_done(&key), "recent key {key} stayed");
        }
    }

    #[test]
    fn board_trim_generation_increments_on_request() {
        let mut board = Board::default();
        assert_eq!(board.trim_generation(), 0);
        board.request_trim();
        assert_eq!(board.trim_generation(), 1);
        board.request_trim();
        assert_eq!(board.trim_generation(), 2);
    }

    #[test]
    fn composite_image_bounds_stretches_display_size_to_fill_stage() {
        use gpui_kit::{Bounds, point, px, size};
        let composite = Composite {
            image: Arc::new(RenderImage::new_releasable(smallvec::SmallVec::from_buf([
                image::Frame::new(image::RgbaImage::new(516, 315)),
            ]))),
            area: (4610, 2814),
            at: (0, 0),
            size: (4610, 2814),
        };
        let stage = Bounds::new(point(px(0.), px(0.)), size(px(2305.), px(1407.)));
        assert_eq!(composite.image_bounds(stage), stage);
    }

    #[test]
    fn releasable_wallpaper_image_frees_cpu_bytes_while_keeping_size() {
        let image = RenderImage::new_releasable(smallvec::SmallVec::from_buf([image::Frame::new(
            image::RgbaImage::new(16, 8),
        )]));
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.size(0).width.0, 16);
        assert_eq!(image.size(0).height.0, 8);
        assert_eq!(image.with_bytes(0, <[u8]>::len), Some(16 * 8 * 4));
        image.release_pixels();
        assert_eq!(image.with_bytes(0, <[u8]>::len), None);
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.size(0).width.0, 16);
        assert_eq!(image.size(0).height.0, 8);
    }
}
