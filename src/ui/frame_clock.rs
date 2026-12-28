//! One redraw clock for everything that animates in the window: custom
//! emoji, animated stickers and inline video. GPUI's own animated images
//! redraw the whole window on every display refresh (120 Hz on ProMotion),
//! relaying out the full tree each time; this clock redraws only as fast
//! as the content needs and stops when nothing animated rendered.
//!
//! Each request is attributed to the cached slice being drawn
//! (`app_slice`); a tick then redraws only the slices that asked, and the
//! rest of the window replays its last frame. Requests made outside any
//! slice redraw the whole app, as before.
//!
//! While a clip also plays on its display, the clock ticks on the main
//! window's content grid (`frame_grid`), the vsyncs the clip draws on too,
//! so they share window frames. An animation
//! layer whose inline clip redraws it more often than its content needs
//! asks for no tick at all ([`layer_redrawn_by_clip`]). Elsewhere it ticks
//! on the display's own vsyncs where it knows them, and runs free on a
//! timer where it does not.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::frame_grid::{self, Lattice, Source, Vsync};
use super::frame_state::ClockLoop;
use gpui_kit::*;
use quill::clock::Instant;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// The main window's display and its refresh period, and how long before
/// it is shown one of its frames starts drawing, as of its frames drawn
/// while the display link ran.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClockTiming {
    pub(super) display: u64,
    pub(super) period: Duration,
    pub(super) lead: Duration,
}

impl ClockTiming {
    /// `timing` after a frame of `display` starting at `now`, shown on
    /// `vsync` (the display link's latest present time); as it was when
    /// that is past (the frame was drawn while the display link was
    /// stopped). A frame starts drawing some time after the display link
    /// asks for it, a busy main thread's well after, so the lead is the
    /// longest lately seen: one frame that started late must not make
    /// every later tick miss its vsync. It shrinks a sixteenth of a frame
    /// at each frame, so a real change still shows.
    pub(super) fn sample(
        timing: Option<Self>,
        display: u64,
        vsync: Vsync,
        now: Instant,
    ) -> Option<Self> {
        let Some(lead) = vsync.at.checked_duration_since(now) else {
            return timing;
        };
        let kept = timing
            .filter(|timing| timing.display == display && timing.period == vsync.period)
            .map_or(Duration::ZERO, |timing| {
                timing.lead.saturating_sub(vsync.period / 16)
            });
        Some(Self {
            display,
            period: vsync.period,
            lead: lead.max(kept).clamp(vsync.period / 2, vsync.period * 3),
        })
    }
}

/// The frame clock between wakes: the rate it ticks at, the vsync its
/// content last drew on, and a tick put off until after a layer's draw.
pub(super) struct ClockRun {
    pub(super) fps: u32,
    last: LastDraw,
    later: Option<(Duration, Option<Instant>)>,
    /// The vsyncs it ticks on, while it ticks on vsyncs.
    lattice: Option<Lattice>,
    /// Wakes in a row with nothing asked.
    idle_wakes: u32,
}

/// [`ClockRun::idle_wakes`] that stop the clock. A wake can beat the draw of
/// the tick before it, and that draw asks for the next tick: stopped there,
/// the clock would restart after the draw, off its phase.
const IDLE_WAKES_TO_STOP: u32 = 2;

/// The vsync the frame clock's content last drew on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LastDraw {
    /// No tick yet: the draw that started the clock, on the latest vsync.
    Start,
    /// A tick on no vsync: its draw comes on the vsync after the latest
    /// one when it woke (the clock plans right after).
    Free,
    On(Instant),
}

impl ClockRun {
    pub(super) fn new(fps: u32) -> Self {
        Self {
            fps,
            last: LastDraw::Start,
            later: None,
            lattice: None,
            idle_wakes: 0,
        }
    }

    pub(super) fn lattice(&self) -> Option<Lattice> {
        self.lattice
    }

    /// How long to sleep for the next tick at `now`, and the vsync it
    /// draws on (`None`: unknown), for a main window drawn as `display`
    /// says.
    pub(super) fn plan(
        &mut self,
        display: Option<(ClockTiming, Vsync)>,
        now: Instant,
    ) -> (Duration, Option<Instant>) {
        if let Some(plan) = self.later.take() {
            return plan;
        }
        let last = display.map(|(_, vsync)| match self.last {
            LastDraw::Start => vsync.at,
            LastDraw::Free => vsync.at + vsync.period,
            LastDraw::On(at) => at,
        });
        tick_wait(display, now, self.fps, last)
    }

    /// The wake for `planned` did `woke`. `false`: the clock stops.
    pub(super) fn woke(&mut self, planned: Option<Instant>, woke: Woke) -> bool {
        match woke {
            Woke::Later(plan) => {
                // Put off after a clip's picture showed content: the clip's
                // frames carry it until then, so their vsyncs are its ticks.
                if let (Some(at), Some(lattice)) = (plan.1, self.lattice.as_mut()) {
                    lattice.at = at;
                }
                self.later = Some(plan);
            }
            Woke::Ticked(0) => {
                self.idle_wakes += 1;
                if self.idle_wakes >= IDLE_WAKES_TO_STOP {
                    self.lattice = None;
                    return false;
                }
                self.last = planned.map_or(LastDraw::Free, LastDraw::On);
            }
            Woke::Ticked(fps) => {
                self.idle_wakes = 0;
                self.fps = fps;
                self.last = planned.map_or(LastDraw::Free, LastDraw::On);
                self.lattice = planned.map(|at| Lattice {
                    at,
                    every: content_frame(fps),
                });
            }
        }
        true
    }
}

impl QuillApp {
    /// Ask for another frame within `1 / fps` seconds. Animated content
    /// calls this each time it renders; the clock stops after two ticks in
    /// a row in which nothing asked.
    #[track_caller]
    pub(super) fn request_animation_tick(&self, fps: u32, cx: &mut Context<Self>) {
        let target = self.slices.current().or(self.frame.tick_view.get());
        self.request_animation_tick_for(target, fps, cx);
    }

    /// [`Self::request_animation_tick`] for what `QuillApp` builds itself
    /// around the slices (the tap effect, the sent sticker's flight): it
    /// renders, and every slice replays.
    #[track_caller]
    pub(super) fn request_app_tick(&self, fps: u32, cx: &mut Context<Self>) {
        if self.painted_behind_viewer(cx) {
            return;
        }
        let target = self.frame.tick_view.get().or(self.slices.app_only_id());
        self.request_animation_tick_for(target, fps, cx);
    }

    /// [`Self::request_app_tick`] for content that can say what a draw
    /// would show: a tick where `still` holds keeps ticking without a draw,
    /// unless something else asked for the same tick. Content ticking
    /// faster than its frames change (the tap effect beside other clips, a
    /// clip held to its file's rate) would otherwise redraw the app for
    /// nothing.
    #[track_caller]
    pub(super) fn request_app_tick_unless(
        &self,
        still: Rc<dyn Fn(TickDraw) -> bool>,
        fps: u32,
        cx: &mut Context<Self>,
    ) {
        if self.painted_behind_viewer(cx) {
            return;
        }
        let target = self.frame.tick_view.get().or(self.slices.app_only_id());
        let unasked = with_cell(&self.frame.animation_targets, |targets| {
            !targets.contains(&target)
        })
        .unwrap_or(false);
        let alone = unasked || target.is_some_and(|id| self.still_tick_of(id));
        self.request_animation_tick_for(target, fps, cx);
        if let Some(id) = target.filter(|_| alone) {
            let tick = StillTick { fps, still };
            with_cell(&self.frame.still_ticks, |ticks| ticks.insert(id, tick));
        }
    }

    fn still_tick_of(&self, target: EntityId) -> bool {
        with_cell(&self.frame.still_ticks, |ticks| ticks.contains_key(&target)).unwrap_or(false)
    }

    /// Whether the tick of `target` draws nothing new
    /// ([`Self::request_app_tick_unless`]): it then keeps ticking.
    fn still_tick(&self, target: EntityId, draw: TickDraw, cx: &mut Context<Self>) -> bool {
        let tick = with_cell(&self.frame.still_ticks, |ticks| ticks.remove(&target)).flatten();
        let Some(tick) = tick.filter(|tick| (tick.still)(draw)) else {
            return false;
        };
        self.request_animation_tick_for(Some(target), tick.fps, cx);
        with_cell(&self.frame.still_ticks, |ticks| ticks.insert(target, tick));
        true
    }

    /// [`Self::request_animation_tick`] for an explicit target: a slice or
    /// the chat list's animation layer by entity id, `None` for the app.
    #[track_caller]
    pub(super) fn request_animation_tick_for(
        &self,
        target: Option<EntityId>,
        fps: u32,
        cx: &mut Context<Self>,
    ) {
        self.request_tick(target, fps, TickGate::App, cx);
    }

    #[track_caller]
    pub(super) fn request_window_view_tick(
        &self,
        view: EntityId,
        window: &Window,
        fps: u32,
        cx: &mut Context<Self>,
    ) {
        with_cell(&self.frame.window_views, |views| views.insert(view));
        let gate = TickGate::OwnWindow {
            active: window.is_window_active(),
        };
        self.request_tick(Some(view), fps, gate, cx);
    }

    /// [`Self::request_animation_tick`] for the whole app that keeps
    /// ticking behind another app: the agent takeover, which the user
    /// watches from the app the agent runs in.
    #[track_caller]
    pub(super) fn request_background_animation_tick(&self, fps: u32, cx: &mut Context<Self>) {
        self.request_tick(None, fps, TickGate::Sound, cx);
    }

    #[track_caller]
    fn request_tick(
        &self,
        target: Option<EntityId>,
        fps: u32,
        gate: TickGate,
        cx: &mut Context<Self>,
    ) {
        // Like tdesktop (`isGifPausedAtLeastFor` → `!widget()->isActive()`),
        // nothing animates behind another app; activation redraws and the
        // content asks again (`observe_window_activation`).
        let own_window_active = gate == TickGate::OwnWindow { active: true };
        let plays_sound = gate == TickGate::Sound;
        if !tick_wanted(self.frame.window_active.get(), plays_sound) && !own_window_active {
            return;
        }
        // A tick for the whole app still comes, whichever window asks; it
        // redraws every window but a covered one (`tick_app`).
        if target.is_some_and(|id| self.tick_hidden(id, cx)) || self.tick_behind_viewer(cx) {
            return;
        }
        // Nor in a chat window the active window hides whole: it skips ticks
        // as it skips the app's redraws (`follow_app_unless_held`).
        if target.is_some_and(|id| self.windows.holds_view(id, cx)) {
            return;
        }
        // `QUILL_TRACE_TICKS=1`: log who keeps the clock running (once a
        // second per call site), to hunt idle redraws.
        if trace_ticks() {
            trace_caller(
                std::panic::Location::caller(),
                fps,
                target,
                self.frame.window_active.get(),
            );
        }
        self.frame.animation_demand.set(
            self.frame
                .animation_demand
                .get()
                .max(fps.clamp(1, MAX_TICK_FPS)),
        );
        with_cell(&self.frame.animation_targets, |targets| {
            targets.insert(target)
        });
        if let Some(id) = target {
            with_cell(&self.frame.still_ticks, |ticks| ticks.remove(&id));
        }
        if plays_sound {
            self.frame.animation_sound.set(true);
        }
        if own_window_active {
            self.frame.own_window_tick.set(true);
        }
        if self.frame.clock_running() {
            return;
        }
        let fps = self.frame.animation_demand.get();
        let clock = Self::clock_task(ClockRun::new(fps), cx);
        self.frame
            .frame_clock
            .set(ClockLoop::Running { _task: clock });
    }

    /// One beat of the frame clock: wait out the planned gap, tick what asked,
    /// and when the clock goes on, hand the next beat to the stage (which drops
    /// this task with the stage it replaces). No loop: the stage owns the one
    /// wait there is.
    fn clock_task(mut run: ClockRun, cx: &mut Context<Self>) -> Task<()> {
        // window-scope: the clock ticks every window's layers by entity id.
        // screen-scope: the frame clock is the app's; each tick draws
        // whichever account is on screen.
        cx.spawn(async move |this, cx| {
            let (wait, vsync) = this
                .update(cx, |this, _| run.plan(this.clock_display(), Instant::now()))
                .unwrap_or((tick_period(run.fps), None));
            cx.background_executor().timer(wait).await;
            let woke = this
                .update(cx, |this, cx| {
                    if let Some(plan) = this.tick_after_draws(run.fps, vsync) {
                        return Woke::Later(plan);
                    }
                    let demand = this.frame.animation_demand.replace(0);
                    let targets = with_cell(&this.frame.animation_targets, std::mem::take)
                        .unwrap_or_default();
                    let window_views =
                        with_cell(&this.frame.window_views, std::mem::take).unwrap_or_default();
                    let sound = this.frame.animation_sound.replace(false);
                    let own_window = this.frame.own_window_tick.replace(false);
                    let app_ticks = tick_wanted(this.frame.window_active.get(), sound);
                    if demand > 0 && (app_ticks || own_window) {
                        note_clock_playing(this.frame.clock_timing.get(), Instant::now(), demand);
                        if app_ticks {
                            if targets.contains(&None) {
                                for id in targets.iter().flatten() {
                                    this.layer_ticked(*id);
                                }
                                this.tick_app(cx);
                            } else {
                                let views: Vec<_> = targets
                                    .into_iter()
                                    .flatten()
                                    .filter(|id| !this.tick_hidden(*id, cx))
                                    .filter(|id| !this.windows.holds_view(*id, cx))
                                    .collect();
                                let draw = this.tick_draw(vsync);
                                // Only the slices with animated content
                                // redraw.
                                for id in views {
                                    if let Some(fps) = this.idle_layer_tick(id, draw) {
                                        this.request_animation_tick_for(Some(id), fps, cx);
                                        continue;
                                    }
                                    if this.still_tick(id, draw, cx) {
                                        continue;
                                    }
                                    this.layer_ticked(id);
                                    let app: &mut App = cx;
                                    app.notify(id);
                                }
                            }
                        } else {
                            // Only the window views' own window is
                            // active: the rest holds still.
                            for id in &window_views {
                                this.layer_ticked(*id);
                            }
                        }
                        let app: &mut App = cx;
                        for id in window_views {
                            app.notify(id);
                        }
                    }
                    Woke::Ticked(demand)
                })
                .unwrap_or(Woke::Ticked(0));
            let runs = run.woke(vsync, woke);
            let lattice = run.lattice();
            let _ = this.update(cx, |this, cx| {
                let display = this.frame.clock_timing.get().map(|timing| timing.display);
                CONTENT_LATTICE.with(|cell| cell.set(display.zip(lattice)));
                // Replacing the stage drops this task; nothing awaits below.
                let next = if runs {
                    ClockLoop::Running {
                        _task: Self::clock_task(run, cx),
                    }
                } else {
                    ClockLoop::Stopped
                };
                this.frame.frame_clock.set(next);
            });
        })
    }

    fn tick_hidden(&self, view: EntityId, cx: &App) -> bool {
        let now = cx.background_executor().now();
        (self.frame.main_covered.get() && self.slices.owns(view))
            || self.slices.under_viewer(view, now)
            || self.windows.under_viewer(view, now)
    }

    /// The main window's display timing and that display's latest vsync,
    /// while its display link reports them.
    fn clock_display(&self) -> Option<(ClockTiming, Vsync)> {
        let timing = self.frame.clock_timing.get()?;
        Some((timing, display_vsync(timing.display)?))
    }

    /// The tick planned for the grid vsync `planned`, put off (see
    /// [`later_tick`]) when every view that asked is an animation layer a
    /// clip's picture redrew since the last tick, or while a clip's pictures
    /// fall between its ticks. `None` when it is due.
    fn tick_after_draws(
        &self,
        fps: u32,
        planned: Option<Instant>,
    ) -> Option<(Duration, Option<Instant>)> {
        let redrawn = with_cell(&self.frame.layers_drawn, |drawn| {
            with_cell(&self.frame.animation_targets, |targets| {
                drawn.redrawn(targets.iter().copied())
            })
        })
        .flatten()
        .flatten();
        let fps = fps.max(self.frame.animation_demand.get());
        later_tick(self.clock_display(), Instant::now(), fps, planned, redrawn)
    }

    /// When a draw this tick asks for shows: on `planned`, the vsync it was
    /// planned for, else the frame after the main window's latest. Without
    /// vsync times, within the main window's next refresh, whichever
    /// window painted last; unknown, a 60 Hz one, the longest look-ahead,
    /// skips least.
    pub(super) fn tick_draw(&self, planned: Option<Instant>) -> TickDraw {
        let refresh = self
            .frame
            .main_refresh
            .get()
            .unwrap_or(Duration::from_secs_f64(1.0 / 60.0));
        let vsync = self.clock_display().map(|(_, vsync)| vsync);
        TickDraw::of(vsync, planned, refresh, Instant::now())
    }

    /// Whether animation layer `painter`, just drawn with content at `fps`
    /// (`tick_animation_layer`), needs a tick: not while a clip's picture
    /// redraws it in time ([`layer_redrawn_by_clip`]). The clock then also
    /// drops what the layer asked before, and stops if nothing else asked:
    /// the picture's draw asks again.
    pub(super) fn layer_wants_tick(&self, painter: EntityId, fps: u32) -> bool {
        if !layer_redrawn_by_clip(self.clock_display(), painter, fps, Instant::now()) {
            return true;
        }
        let emptied = with_cell(&self.frame.animation_targets, |targets| {
            targets.remove(&Some(painter));
            targets.is_empty()
        });
        if emptied == Some(true) {
            self.frame.animation_demand.set(0);
        }
        false
    }

    /// Note that animation layer `painter`, with content at `fps`, drew on
    /// this frame of the main window (`tick_animation_layer`), for
    /// [`Self::tick_after_draws`].
    pub(super) fn note_layer_drawn(&self, painter: EntityId, fps: u32) {
        if let Some((_, vsync)) = self.clock_display() {
            let counts = clip_frame_keeps_time(Some(painter), vsync, content_frame(fps));
            with_cell(&self.frame.layers_drawn, |drawn| {
                drawn.drawn(painter, vsync.at, counts)
            });
        }
    }

    fn layer_ticked(&self, id: EntityId) {
        with_cell(&self.frame.layers_drawn, |drawn| drawn.ticked(id));
    }

    /// Note the main window's display, its refresh period and how far
    /// ahead of its present time this frame started (`QuillApp::render`),
    /// for the clock's content grid ([`ClockTiming::sample`]).
    pub(super) fn note_frame_timing(&self, window: &Window, cx: &App) {
        self.frame.main_refresh.set(window.refresh_interval(cx));
        // Only macOS reports vsync times (`display_vsync`), so elsewhere the
        // display lookup on every render would be thrown away.
        if !cfg!(target_os = "macos") {
            return;
        }
        // The id GPUI keeps: `display` asks WindowServer for every display.
        let Some(display) = window.display_id().map(u64::from) else {
            return;
        };
        if let Some(vsync) = display_vsync(display) {
            let timing = self.frame.clock_timing.get();
            self.frame.clock_timing.set(ClockTiming::sample(
                timing,
                display,
                vsync,
                Instant::now(),
            ));
        }
    }
}

/// Run `f` on a frame cell. Nothing runs if the cell is already borrowed,
/// so a re-entrant request skips its bookkeeping instead of panicking.
fn with_cell<T, R>(cell: &RefCell<T>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
    cell.try_borrow_mut().ok().map(|mut value| f(&mut value))
}

/// How long until the next tick at `now` of content at `fps`, and the
/// vsync it draws on, for a main window drawn as `display` says with that
/// display's latest vsync, if known: one content frame after `last` (the
/// vsync the content last drew on) on the content grid while a clip also
/// plays on the display (`frame_grid`), else on the display's vsyncs; one
/// period at `fps` from now where no vsync fits.
fn tick_wait(
    display: Option<(ClockTiming, Vsync)>,
    now: Instant,
    fps: u32,
    last: Option<Instant>,
) -> (Duration, Option<Instant>) {
    let on_vsync = display.zip(last).and_then(|((timing, vsync), last)| {
        if !vsync.fresh(now) {
            return None;
        }
        frame_grid::display_grid(timing.display, vsync, now)
            .filter(|_| frame_grid::shared(timing.display, Source::Clock, now))
            .and_then(|grid| frame_grid::clock_tick(&grid, timing.lead, last, now, fps))
            .or_else(|| frame_grid::vsync_tick(vsync, timing.lead, last, now, fps))
    });
    match on_vsync {
        Some((wake, vsync)) => (wake.saturating_duration_since(now), Some(vsync)),
        None => (tick_period(fps), None),
    }
}

/// The clock ticked content at `fps` on the main window's display at `now`
/// (`timing`), so a clip there shares its grid.
pub(super) fn note_clock_playing(timing: Option<ClockTiming>, now: Instant, fps: u32) {
    if let Some(timing) = timing {
        let next = now.checked_add(tick_period(fps)).unwrap_or(now);
        frame_grid::note_playing(timing.display, Source::Clock, now, next);
    }
}

/// When the draw a tick asks for shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) enum TickDraw {
    /// On this vsync.
    On(Instant),
    /// Within this long of now: its vsync is not known.
    Within(Duration),
}

impl TickDraw {
    pub(super) fn of(
        vsync: Option<Vsync>,
        planned: Option<Instant>,
        refresh: Duration,
        now: Instant,
    ) -> Self {
        let next = || {
            let shown = vsync.filter(|vsync| vsync.fresh(now))?.target(now);
            shown.at.checked_add(shown.period)
        };
        planned
            .or_else(next)
            .map_or(Self::Within(refresh), Self::On)
    }
}

/// An app tick that needs no draw while `still` holds, with the rate to
/// keep ticking at ([`QuillApp::request_app_tick_unless`]).
pub(super) struct StillTick {
    fps: u32,
    still: Rc<dyn Fn(TickDraw) -> bool>,
}

/// What a wake of the frame clock did.
pub(super) enum Woke {
    /// Ticked what asked at this rate (0: nothing asked).
    Ticked(u32),
    /// Nothing was due yet: wait this long, for that vsync.
    Later((Duration, Option<Instant>)),
}

/// The tick planned for the grid vsync `planned` waits when every view
/// that asked is an animation layer drawn again after the tick before it
/// (a clip's picture redrew it, with its emoji), the oldest on `redrawn`:
/// the tick then comes one content frame after that draw, sharing the
/// clip's next window frame. A tick is never put off for being late: the
/// frame after `redrawn` is counted from that draw, not from `now`, and a
/// tick's own draw is no redraw (`LayerDraws`). Likewise while a clip's
/// pictures come between the clock's ticks in a view of its own
/// ([`clip_beat`]): the clock moves onto them. `None` when it is due.
pub(super) fn later_tick(
    display: Option<(ClockTiming, Vsync)>,
    now: Instant,
    fps: u32,
    planned: Option<Instant>,
    redrawn: Option<Instant>,
) -> Option<(Duration, Option<Instant>)> {
    let planned = planned?;
    let (timing, vsync) = display?;
    let grid = frame_grid::display_grid(timing.display, vsync, now)?;
    if !frame_grid::shared(timing.display, Source::Clock, now) {
        return None;
    }
    let redrawn = redrawn.or_else(|| clip_beat(timing.display, &grid, fps, planned, now))?;
    let due = frame_grid::content_due(&grid, redrawn, fps)?;
    if due <= planned + Duration::from_millis(1) {
        return None;
    }
    let (wake, at) = frame_grid::clock_tick(&grid, timing.lead, redrawn, now, fps)?;
    Some((wake.saturating_duration_since(now), Some(at)))
}

thread_local! {
    /// The main window's display and the vsyncs the clock ticks its content
    /// on, while it ticks on vsyncs.
    static CONTENT_LATTICE: Cell<Option<(u64, Lattice)>> = const { Cell::new(None) };
}

/// The time content a window on `display` paints at `now` plays at
/// ([`content_at`]).
pub(in crate::ui) fn content_now(display: Option<u64>, now: Instant) -> Instant {
    let Some(display) = display else {
        return now;
    };
    let lattice = CONTENT_LATTICE
        .with(Cell::get)
        .filter(|(clock, _)| *clock == display)
        .map(|(_, lattice)| lattice);
    content_at(now, display_vsync(display), lattice)
}

/// The time content painted at `now` plays at, on a display whose latest
/// vsync is `vsync`, while the clock ticks there on `lattice`: the vsync
/// its frame shows on, so a late paint moves nothing, or the last tick's
/// there (`frame_grid::content_time`) unless that frame draws a picture of
/// a clip keeping time with it. `now` without a recent vsync: the display
/// reports none (Windows, Linux), or its display link has stopped.
pub(super) fn content_at(now: Instant, vsync: Option<Vsync>, lattice: Option<Lattice>) -> Instant {
    let Some(shown) = vsync.filter(|vsync| vsync.fresh(now)) else {
        return now;
    };
    let shown = shown.target(now);
    match lattice {
        Some(lattice) if !clip_frame_keeps_time(None, shown, lattice.every) => {
            frame_grid::content_time(shown, lattice)
        }
        _ => shown.at,
    }
}

/// One frame of content at `fps`.
fn content_frame(fps: u32) -> Duration {
    Duration::from_secs_f64(1.0 / f64::from(fps.max(1)))
}

/// `display`'s latest vsync as its display link reported it (macOS).
#[cfg(target_os = "macos")]
fn display_vsync(display: u64) -> Option<Vsync> {
    let (hint, period) = gpui_platform_macos::present_timing(display);
    let ((at, _), period) = hint.zip(period)?;
    Some(Vsync { at, period })
}

/// No display link: no vsync times, so no content grid.
#[cfg(not(target_os = "macos"))]
fn display_vsync(_: u64) -> Option<Vsync> {
    None
}

/// The fastest the clock ticks: animated stickers on a 120 Hz display
/// (`sticker_player`).
pub(super) const MAX_TICK_FPS: u32 = 120;

/// The wait between two ticks at `fps`. A tick only marks the window for
/// its next display frame, so at display-like rates the wait is a little
/// shorter than a frame: a tick is then pending at every display frame
/// instead of now and then landing just after one (a skipped frame).
fn tick_period(fps: u32) -> Duration {
    let frame = 1.0 / f64::from(fps.max(1));
    if fps >= 48 {
        Duration::from_secs_f64(frame * 0.92)
    } else {
        Duration::from_secs_f64(frame)
    }
}

/// A frame-clock tick for the whole app that leaves the main window out:
/// sent while the active chat window covers it (`QuillApp::tick_app`), to
/// the views that follow the app ([`follow_app`]).
pub(in crate::ui) struct AppTick;

impl EventEmitter<AppTick> for QuillApp {}

/// Follow the app from a view in a window other than the main one: redraw
/// on each change to the app and on each [`AppTick`], so content there that
/// asks for whole-app ticks keeps animating while the main window does not
/// redraw. A cached view that follows the app redraws with it.
pub(in crate::ui) fn follow_app<V: 'static>(
    app: &Entity<QuillApp>,
    cx: &mut Context<V>,
) -> Subscription {
    Subscription::join(
        cx.observe(app, |_, _, cx| cx.notify()),
        cx.subscribe(app, |_, _, _: &AppTick, cx| cx.notify()),
    )
}

/// The app's animation gate as `QuillApp::follow_windows` last set it, for
/// the clips' frame requests, which only have their own window at hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct AppGate {
    /// A Quill window is active: `FrameState::window_active` itself, the
    /// same cell, not a copy of it.
    pub(super) active: std::rc::Rc<std::cell::Cell<bool>>,
    /// The windows whose own content holds still meanwhile: those the
    /// active window hides whole (`chat_window::cover`).
    pub(super) held: Vec<WindowId>,
    /// The windows whose focus keeps the clock running: the main window
    /// and the chat windows.
    pub(super) counted: Vec<WindowId>,
}

impl Global for AppGate {}

impl AppGate {
    /// Whether content in `window` animates under this gate.
    fn animates(&self, window: WindowId) -> bool {
        self.active.get() && !self.held.contains(&window)
    }

    /// Whether the window in focus, if any, is one the clock ticks for.
    /// Asked of the platform, not of `active`, which is false for a moment
    /// while focus moves from one Quill window to another.
    pub(super) fn focused(cx: &App) -> bool {
        cx.active_window().is_some_and(|window| {
            cx.try_global::<AppGate>()
                .is_none_or(|gate| gate.counted.contains(&window.window_id()))
        })
    }

    /// Whether `window` is hidden whole behind the active window.
    pub(super) fn holds(cx: &App, window: WindowId) -> bool {
        cx.try_global::<AppGate>()
            .is_some_and(|gate| gate.held.contains(&window))
    }
}

/// [`follow_app`] for a chat window in `window`, which skips the redraws
/// while the active window hides it whole: nobody sees them.
/// `QuillApp::follow_windows` redraws it once it shows again.
pub(in crate::ui) fn follow_app_unless_held<V: 'static>(
    app: &Entity<QuillApp>,
    window: WindowId,
    cx: &mut Context<V>,
) -> Subscription {
    Subscription::join(
        cx.observe(app, move |_, _, cx| {
            if !AppGate::holds(cx, window) {
                cx.notify();
            }
        }),
        cx.subscribe(app, move |_, _, _: &AppTick, cx| {
            if !AppGate::holds(cx, window) {
                cx.notify();
            }
        }),
    )
}

/// What lets a tick request through while no main or chat window is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TickGate {
    /// Nothing: content in the main or a chat window.
    App,
    /// Media playing with sound, or the agent takeover.
    Sound,
    /// A view in a window of its own (the voice chat window), which ticks
    /// while that window is active.
    OwnWindow { active: bool },
}

/// Whether a frame-clock tick may run: always while the window is active,
/// and in the background only for media playing with sound.
fn tick_wanted(window_active: bool, plays_sound: bool) -> bool {
    window_active || plays_sound
}

/// Whether focus is on a window the clock ticks for: what it moves would
/// otherwise stand still.
pub(super) fn focused(cx: &App) -> bool {
    assume_active() || AppGate::focused(cx)
}

/// `QUILL_ASSUME_ACTIVE=1`: animate as if the window had focus, so CPU can
/// be measured on a demo window launched from a terminal (which macOS does
/// not bring to the front).
pub(super) fn assume_active() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("QUILL_ASSUME_ACTIVE").is_some())
}

#[path = "frame_clips.rs"]
mod clips;
pub(crate) use clips::*;

#[path = "frame_trace.rs"]
mod trace;
pub(super) use trace::*;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "idle_frames_tests.rs"]
mod idle_frames_tests;

#[cfg(test)]
mod tests {
    use super::tick_wanted;

    #[test]
    fn ticks_at_display_rates_land_before_each_display_frame() {
        use super::tick_period;
        use std::time::Duration;
        assert_eq!(tick_period(30), Duration::from_secs_f64(1.0 / 30.0));
        assert!(tick_period(60) < Duration::from_secs_f64(1.0 / 60.0));
        assert!(tick_period(120) < Duration::from_secs_f64(1.0 / 120.0));
        assert!(tick_period(120) > Duration::from_secs_f64(1.0 / 144.0));
        assert_eq!(tick_period(0), Duration::from_secs(1));
    }

    #[test]
    fn nothing_ticks_behind_another_app() {
        assert!(tick_wanted(true, false));
        assert!(!tick_wanted(false, false));
    }

    #[test]
    fn media_with_sound_keeps_playing_in_the_background() {
        assert!(tick_wanted(false, true));
    }

    #[test]
    fn a_video_request_is_in_flight_for_its_own_view_until_it_is_lost() {
        use super::video_request_in_flight;
        use gpui_kit::EntityId;
        use quill::clock::Instant;
        use std::time::Duration;
        let now = Instant::now();
        let view = EntityId::from(1u64);
        let other = EntityId::from(2u64);
        let lost_at = now + Duration::from_millis(250);
        assert!(!video_request_in_flight(None, view, now));
        assert!(video_request_in_flight(Some((view, lost_at)), view, now));
        // Left by a closed window: not this view's.
        assert!(!video_request_in_flight(Some((other, lost_at)), view, now));
        // Past its deadline: lost, ask again.
        assert!(!video_request_in_flight(
            Some((view, lost_at)),
            view,
            lost_at + Duration::from_millis(1)
        ));
    }

    /// With the test platform: the request is recorded, held while in
    /// flight, and cleared when its frame comes.
    #[cfg(feature = "demo-capture")]
    #[gpui_kit::test]
    fn a_video_request_clears_when_its_frame_comes(cx: &mut gpui_kit::TestAppContext) {
        use super::{VideoFrameAsk, request_video_frame};
        use crate::ui::video_player::FrameRequested;
        use gpui_kit::{Context, EntityId, IntoElement, ParentElement, Render, Window, div};
        use std::time::Duration;

        struct Blank;
        impl Render for Blank {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().child("")
            }
        }

        let ask = |requested: &FrameRequested| VideoFrameAsk {
            display: None,
            next_due: None,
            interval: Duration::from_millis(8),
            lead: Duration::from_millis(8),
            even_spacing: None,
            plays_sound: true,
            keep_alive: false,
            requested: requested.clone(),
        };
        let (view, vcx) = cx.add_window_view(|_, _| Blank);
        let target = view.entity_id();
        let requested = FrameRequested::default();
        vcx.update(|window, cx| request_video_frame(target, ask(&requested), window, cx));
        let first = requested.get();
        assert!(first.is_some_and(|(view, _)| view == target));
        // A second draw in the same frame asks nothing more.
        vcx.update(|window, cx| request_video_frame(target, ask(&requested), window, cx));
        assert_eq!(requested.get(), first);
        let ran = vcx.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(ran, 1, "one frame callback for both draws");
        assert_eq!(requested.get(), None);
        // Another view's request in flight does not hold this one back.
        let other = EntityId::from(u64::MAX);
        requested.set(Some((
            other,
            quill::clock::Instant::now() + Duration::from_secs(1),
        )));
        vcx.update(|window, cx| request_video_frame(target, ask(&requested), window, cx));
        assert!(requested.get().is_some_and(|(view, _)| view == target));
    }

    /// The main thread stalls past a sleeping clip's deadline and another
    /// clip draws first: the sleeping clip still wakes and asks for its
    /// frame.
    #[cfg(feature = "demo-capture")]
    #[gpui_kit::test]
    fn a_clip_past_its_deadline_keeps_its_wake_up(cx: &mut gpui_kit::TestAppContext) {
        use super::{VideoFrameAsk, forget_video_requests, request_video_frame, video_request};
        use crate::ui::video_player::FrameRequested;
        use gpui_kit::{Context, IntoElement, ParentElement, Render, Window, div};
        use quill::clock::Instant;
        use std::time::Duration;

        struct Blank;
        impl Render for Blank {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().child("")
            }
        }

        forget_video_requests();
        let hour = Duration::from_secs(3600);
        let frame = Duration::from_millis(8);
        let (view, vcx) = cx.add_window_view(|_, _| Blank);
        let target = view.entity_id();
        let sleeper = FrameRequested::default();
        let ask = VideoFrameAsk {
            display: None,
            next_due: Instant::now().checked_add(hour),
            interval: frame,
            lead: frame,
            even_spacing: None,
            plays_sound: true,
            keep_alive: false,
            requested: sleeper.clone(),
        };
        vcx.update(|window, cx| request_video_frame(target, ask, window, cx));
        assert!(sleeper.get().is_some(), "the clip sleeps");
        // The other clip draws when the sleeper counts as lost.
        let other = FrameRequested::default();
        let late = Instant::now() + 2 * hour;
        video_request(&other, target, late, None, None, frame, frame, None);
        vcx.executor().advance_clock(2 * hour);
        vcx.run_until_parked();
        let ran = vcx.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(ran, 1, "the sleeping clip woke and asked for a frame");
        assert_eq!(sleeper.get(), None);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "frame_clock_window_view_tests.rs"]
mod window_view_tests;
