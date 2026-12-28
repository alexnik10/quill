//! Telegram Desktop motion for the history view: new-message reveal,
//! selection-mode fades and the selection top bar slide.
//!
//! Pure timing and curve math lives here (unit-tested); the views read
//! [`MotionState`] while rendering and ask for frames through the shared
//! frame clock (`QuillApp::request_animation_tick`) only while something
//! is moving. Nothing here uses GPUI's `with_animation`.
//!
//! References (tdesktop, read-only):
//! - `history/history_widget.cpp:8607` `startItemRevealAnimations`: a new
//!   message at the bottom reveals over `st::itemRevealDuration` (150 ms,
//!   `ui/chat/chat.style:58`) with `anim::easeOutCirc`.
//! - `history/view/history_view_list_widget.cpp:1713` `inSelectionMode`:
//!   the selection checkboxes fade over `st::universalDuration` (120 ms,
//!   `lib_ui/ui/basic.style:135`), linear.
//! - `history/view/history_view_top_bar_widget.cpp:1750`
//!   `toggleSelectedControls`: the selection buttons slide over
//!   `st::slideWrapDuration` (150 ms, `lib_ui/ui/basic.style:100`) with
//!   `anim::easeOutCirc`.
//! - `ui/effects/round_checkbox.cpp:294` `RoundCheckbox::setChecked`: a
//!   160 ms linear check. How the check paints along that run is Quill's
//!   own (`select_check::Frame`).
#![deny(clippy::indexing_slicing)]

use quill::clock::Instant;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// `st::itemRevealDuration`.
pub(crate) const REVEAL_DURATION: Duration = Duration::from_millis(150);
/// `st::universalDuration`.
pub(crate) const SELECTION_MODE_DURATION: Duration = Duration::from_millis(120);
/// `st::slideWrapDuration`.
pub(crate) const SELECTION_BAR_DURATION: Duration = Duration::from_millis(150);
/// `st::msgSelectionCheck.duration` (`defaultRoundCheckbox`).
pub(crate) const CHECK_DURATION: Duration = Duration::from_millis(160);
/// Crisp context menu and reaction popover settle duration.
pub(crate) const MENU_ENTER_DURATION: Duration = Duration::from_millis(140);
/// Standard slide/fade duration for bars and banners entering.
pub(crate) const BAR_ENTER_DURATION: Duration = Duration::from_millis(160);
/// Standard exit duration for bars, banners, and corner controls.
pub(crate) const BAR_EXIT_DURATION: Duration = Duration::from_millis(120);
/// Toast entrance duration.
pub(crate) const TOAST_ENTER_DURATION: Duration = Duration::from_millis(180);
/// Left folder rail active-indicator vertical glide duration.
pub(crate) const RAIL_INDICATOR_DURATION: Duration = Duration::from_millis(180);
/// Jump-to-message arrival bloom duration.
pub(crate) const PULSE_ARRIVE_DURATION: Duration = Duration::from_millis(160);
/// Jump-to-message peak hold duration before fading out.
pub(crate) const PULSE_HOLD_DURATION: Duration = Duration::from_millis(240);
/// Jump-to-message fade-out duration.
pub(crate) const PULSE_RELEASE_DURATION: Duration = Duration::from_millis(1100);
/// Static highlight duration when reduced motion or power saving is active.
pub(crate) const PULSE_STATIC_HOLD_DURATION: Duration = Duration::from_millis(1200);
/// How far an outgoing bubble slides left to make room for the check
/// (`st::msgSelectionOffset`, widened for Quill's check).
pub(crate) const SELECTION_OFFSET: f32 = quill::chat_wide::MSG_SELECTION_OFFSET;
/// The strip at the bottom of a row the check is centred in: a one-line
/// bubble and the row's margins around it.
pub(crate) const CHECK_LANE: f32 = 41.;
/// Height guessed for a revealed row before its real height was painted.
pub(crate) const REVEAL_HEIGHT_GUESS: f32 = 56.;

thread_local! {
    /// How long short movements take, against the lengths above: the style's
    /// `motion.length`. One style draws all windows, on this one thread.
    static LENGTH: Cell<f32> = const { Cell::new(1.) };
}

/// `motion.length` of the style that is drawn.
pub(in crate::ui) fn set_length(length: f32) {
    LENGTH.with(|held| held.set(length));
}

/// A short movement usually `usual` long, as long as the style has it.
pub(crate) fn short(usual: Duration) -> Duration {
    match LENGTH.with(Cell::get) {
        1. => usual,
        length => usual.mul_f32(length),
    }
}

/// `elapsed / total`, clamped to `0..=1`.
pub(crate) fn progress(elapsed: Duration, total: Duration) -> f32 {
    if total.is_zero() {
        return 1.;
    }
    (elapsed.as_secs_f32() / total.as_secs_f32()).clamp(0., 1.)
}

/// `anim::easeOutCirc`.
pub(crate) fn ease_out_circ(t: f32) -> f32 {
    let t = t.clamp(0., 1.) - 1.;
    (1. - t * t).sqrt()
}

pub(crate) fn linear(t: f32) -> f32 {
    t.clamp(0., 1.)
}

/// Cubic ease-out curve: brisk arrival, gentle settle.
pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let u = 1. - t.clamp(0., 1.);
    1. - u * u * u
}

/// Symmetric cubic ease-in-out curve for smooth lateral or vertical shifts.
#[cfg(test)]
pub(crate) fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        4. * t * t * t
    } else {
        let u = -2. * t + 2.;
        1. - (u * u * u) / 2.
    }
}

/// Linear interpolation clamped to `t` in `0.0..=1.0`.
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0., 1.)
}

/// Curves shared across Quill's explicit-state UI motion helpers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MotionCurve {
    #[default]
    EaseOutCubic,
}

impl MotionCurve {
    /// Evaluates the curve at normalized progress `t` in `0.0..=1.0`.
    pub(crate) fn apply(self, t: f32) -> f32 {
        match self {
            Self::EaseOutCubic => ease_out_cubic(t),
        }
    }
}

/// Whether micro-interactions may animate on screen (respecting both OS/GPUI
/// `reduce_motion` and Quill's power-saving switches).
pub(crate) fn ui_motion_enabled(cx: &gpui_kit::App) -> bool {
    !cx.reduce_motion() && !quill::power_saving::reduce_motion_now()
}

/// Sample returned by [`ScalarMotion::sample`] for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MotionSample {
    pub(crate) value: f32,
    pub(crate) raw_t: f32,
    pub(crate) eased_t: f32,
    pub(crate) active: bool,
}

impl MotionSample {
    const fn settled(value: f32) -> Self {
        Self {
            value,
            raw_t: 1.0,
            eased_t: 1.0,
            active: false,
        }
    }
}

/// Explicit-state scalar glide (`Settled` or `Moving`), supporting mid-flight
/// target changes, zero-wakeup completion, and reduced-motion snapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ScalarMotion {
    Settled(f32),
    Moving {
        from: f32,
        to: f32,
        started: Instant,
        duration: Duration,
        curve: MotionCurve,
    },
}

impl Default for ScalarMotion {
    fn default() -> Self {
        Self::Settled(0.0)
    }
}

impl ScalarMotion {
    pub(crate) const fn settled(value: f32) -> Self {
        Self::Settled(value)
    }

    pub(crate) fn target(&self) -> f32 {
        match *self {
            Self::Settled(value) | Self::Moving { to: value, .. } => value,
        }
    }

    pub(crate) fn is_moving(&self) -> bool {
        matches!(self, Self::Moving { .. })
    }

    /// Interpolated value at `now` without mutating the stage.
    pub(crate) fn value_at(&self, now: Instant) -> f32 {
        match *self {
            Self::Settled(value) => value,
            Self::Moving {
                from,
                to,
                started,
                duration,
                curve,
            } => {
                let t = progress(elapsed_since(started, now), duration);
                lerp(from, to, curve.apply(t))
            }
        }
    }

    /// Transitions toward `to`, starting from the current interpolated value if
    /// already in flight and scaling duration proportionally on reversals.
    pub(crate) fn go(
        &mut self,
        to: f32,
        full_duration: Duration,
        curve: MotionCurve,
        animate: bool,
        now: Instant,
    ) {
        if !animate || full_duration.is_zero() {
            *self = Self::Settled(to);
            return;
        }
        if (self.target() - to).abs() < 1e-5 {
            return;
        }
        let full_duration = short(full_duration);
        let current = self.value_at(now);
        if (to - current).abs() < 1e-4 {
            *self = Self::Settled(to);
            return;
        }
        let duration = match *self {
            Self::Moving {
                from: prev_from,
                to: prev_to,
                ..
            } if (prev_to - prev_from).abs() > 1e-4 => {
                let ratio = ((to - current).abs() / (prev_to - prev_from).abs()).clamp(0.2, 1.0);
                full_duration.mul_f32(ratio)
            }
            _ => full_duration,
        };
        *self = Self::Moving {
            from: current,
            to,
            started: now,
            duration,
            curve,
        };
    }

    /// Samples at `now`, settling cleanly back to `Settled(to)` once complete
    /// or when `animate` turns false.
    pub(crate) fn sample(&mut self, animate: bool, now: Instant) -> MotionSample {
        match *self {
            Self::Settled(value) => MotionSample::settled(value),
            Self::Moving {
                from,
                to,
                started,
                duration,
                curve,
            } => {
                let elapsed = elapsed_since(started, now);
                if !animate || duration.is_zero() || elapsed >= duration {
                    *self = Self::Settled(to);
                    MotionSample::settled(to)
                } else {
                    let raw_t = progress(elapsed, duration);
                    let eased_t = curve.apply(raw_t);
                    MotionSample {
                        value: lerp(from, to, eased_t),
                        raw_t,
                        eased_t,
                        active: true,
                    }
                }
            }
        }
    }
}

/// Sample returned by [`RevealMotion::sample`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RevealSample {
    pub(crate) eased: f32,
    pub(crate) direction: f32,
    pub(crate) active: bool,
}

impl RevealSample {
    const SETTLED: Self = Self {
        eased: 1.0,
        direction: 0.0,
        active: false,
    };
}

/// Explicit stage for a one-shot entrance reveal (`0 -> 1`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum RevealMotion {
    #[default]
    Settled,
    Revealing {
        started: Instant,
        duration: Duration,
        curve: MotionCurve,
        direction: f32,
    },
}

impl RevealMotion {
    /// Starts a reveal if `animate` is true, or snaps directly to `Settled`.
    pub(crate) fn trigger(
        &mut self,
        duration: Duration,
        curve: MotionCurve,
        direction: f32,
        animate: bool,
        now: Instant,
    ) {
        *self = if !animate || duration.is_zero() {
            Self::Settled
        } else {
            Self::Revealing {
                started: now,
                duration: short(duration),
                curve,
                direction,
            }
        };
    }

    /// Samples at `now`, resetting to `Settled` when done or when `animate` is false.
    pub(crate) fn sample(&mut self, animate: bool, now: Instant) -> RevealSample {
        match *self {
            Self::Settled => RevealSample::SETTLED,
            Self::Revealing {
                started,
                duration,
                curve,
                direction,
            } => {
                let elapsed = elapsed_since(started, now);
                if !animate || duration.is_zero() || elapsed >= duration {
                    *self = Self::Settled;
                    RevealSample::SETTLED
                } else {
                    let raw_t = progress(elapsed, duration);
                    RevealSample {
                        eased: curve.apply(raw_t),
                        direction,
                        active: true,
                    }
                }
            }
        }
    }
}

/// Sample returned by [`PulseMotion::sample`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PulseSample {
    pub(crate) intensity: f32,
    pub(crate) active: bool,
    pub(crate) needs_tick: bool,
}

impl PulseSample {
    const IDLE: Self = Self {
        intensity: 0.0,
        active: false,
        needs_tick: false,
    };
}

/// Explicit stage for a crisp arrival highlight pulse (bloom -> hold -> fade),
/// falling back to a static zero-tick tint under reduced motion.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum PulseMotion {
    #[default]
    Idle,
    Active {
        started: Instant,
        arrive: Duration,
        hold: Duration,
        release: Duration,
    },
    Static {
        until: Instant,
    },
}

impl PulseMotion {
    pub(crate) fn start(
        animate: bool,
        now: Instant,
        arrive: Duration,
        hold: Duration,
        release: Duration,
        static_hold: Duration,
    ) -> Self {
        if animate {
            Self::Active {
                started: now,
                arrive,
                hold,
                release,
            }
        } else {
            Self::Static {
                until: now.checked_add(static_hold).unwrap_or(now),
            }
        }
    }

    pub(crate) fn sample(&mut self, animate: bool, now: Instant) -> PulseSample {
        match *self {
            Self::Idle => PulseSample::IDLE,
            Self::Static { until } => {
                if now >= until {
                    *self = Self::Idle;
                    PulseSample::IDLE
                } else {
                    PulseSample {
                        intensity: 0.6,
                        active: true,
                        needs_tick: false,
                    }
                }
            }
            Self::Active {
                started,
                arrive,
                hold,
                release,
            } => {
                if !animate {
                    let until = started
                        .checked_add(PULSE_STATIC_HOLD_DURATION)
                        .unwrap_or(now);
                    if now >= until {
                        *self = Self::Idle;
                        return PulseSample::IDLE;
                    }
                    *self = Self::Static { until };
                    return PulseSample {
                        intensity: 0.6,
                        active: true,
                        needs_tick: false,
                    };
                }
                let elapsed = elapsed_since(started, now);
                let hold_end = arrive.saturating_add(hold);
                let total = hold_end.saturating_add(release);
                if elapsed >= total {
                    *self = Self::Idle;
                    PulseSample::IDLE
                } else if elapsed < arrive {
                    let t = progress(elapsed, arrive);
                    PulseSample {
                        intensity: ease_out_cubic(t),
                        active: true,
                        needs_tick: true,
                    }
                } else if elapsed < hold_end {
                    PulseSample {
                        intensity: 1.0,
                        active: true,
                        needs_tick: true,
                    }
                } else {
                    let fade_elapsed = elapsed.saturating_sub(hold_end);
                    let t = progress(fade_elapsed, release);
                    PulseSample {
                        intensity: 1.0 - ease_out_cubic(t),
                        active: true,
                        needs_tick: true,
                    }
                }
            }
        }
    }
}

/// How far a bottom-pinned history is still displaced downwards, `elapsed`
/// after `height` px of new rows arrived: the rows start fully hidden below
/// the bottom edge and rise into place (`revealItemsCallback`).
pub(crate) fn reveal_shift(elapsed: Duration, height: f32) -> f32 {
    height * (1. - ease_out_circ(progress(elapsed, short(REVEAL_DURATION))))
}

/// Whether a reveal started `elapsed` ago still moves.
pub(crate) fn reveal_active(elapsed: Duration) -> bool {
    elapsed < short(REVEAL_DURATION)
}

/// Debugging aid: `QUILL_MOTION_HOLD_MS=40` freezes every motion at that
/// elapsed time, so a capture can show a mid-animation frame.
fn hold() -> Option<Duration> {
    static HOLD: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *HOLD.get_or_init(|| {
        std::env::var("QUILL_MOTION_HOLD_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
            .map(Duration::from_millis)
    })
}

/// Whether motion is frozen for a capture (`QUILL_MOTION_HOLD_MS`).
pub(crate) fn held() -> bool {
    hold().is_some()
}

/// Whether the user turned interface animations off (power saving).
pub(crate) fn interface_animations_off() -> bool {
    quill::power_saving::on(quill::power_saving::Flag::Animations)
}

/// Time since `since`, or the frozen time under `QUILL_MOTION_HOLD_MS`.
pub(crate) fn elapsed_since(since: Instant, now: Instant) -> Duration {
    hold().unwrap_or_else(|| now.saturating_duration_since(since))
}

/// A value that glides between `from` and `to`, like tdesktop's
/// `Ui::Animations::Simple`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    from: f32,
    to: f32,
    since: Instant,
    duration: Duration,
    ease: fn(f32) -> f32,
}

impl Glide {
    pub(crate) fn settled(at: f32, now: Instant, ease: fn(f32) -> f32) -> Self {
        Self {
            from: at,
            to: at,
            since: now,
            duration: Duration::ZERO,
            ease,
        }
    }

    pub(crate) fn value(&self, now: Instant) -> f32 {
        let t = progress(elapsed_since(self.since, now), self.duration);
        self.from + (self.to - self.from) * (self.ease)(t)
    }

    pub(crate) fn target(&self) -> f32 {
        self.to
    }

    pub(crate) fn animating(&self, now: Instant) -> bool {
        elapsed_since(self.since, now) < self.duration
    }

    /// Head for `to` from wherever the value is now. The run lasts
    /// `full` scaled by the distance left (tdesktop's `change`), or snaps
    /// when `animate` is false.
    pub(crate) fn go(&mut self, to: f32, full: Duration, animate: bool, now: Instant) {
        self.go_eased(to, full, animate, now, self.ease);
    }

    /// [`Self::go`] on a curve of its own: the new run uses `ease`, from
    /// where the old curve had got to.
    pub(crate) fn go_eased(
        &mut self,
        to: f32,
        full: Duration,
        animate: bool,
        now: Instant,
        ease: fn(f32) -> f32,
    ) {
        if self.to == to {
            return;
        }
        let from = self.value(now);
        self.from = from;
        self.to = to;
        self.since = now;
        self.ease = ease;
        // "Interface animations" off in Battery and animations: snap.
        let animate = animate && !interface_animations_off();
        self.duration = if animate {
            short(full).mul_f32((to - from).abs().clamp(0., 1.))
        } else {
            Duration::ZERO
        };
    }
}

/// Horizontal room an outgoing bubble gives the check circle at selection
/// progress `mode` (`AdditionalSpaceForSelectionCheckbox`, the
/// narrow-column case).
pub(crate) fn bubble_slide(mode: f32) -> f32 {
    SELECTION_OFFSET * mode.clamp(0., 1.)
}

/// New rows revealing at the bottom of the history.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reveal {
    pub(crate) started: Instant,
    /// Index of the first row that arrived.
    pub(crate) first_row: usize,
    /// Displacement still left from earlier arrivals when this one began.
    pub(crate) carry: f32,
}

#[derive(Debug)]
struct CheckAnim {
    checked: bool,
    glide: Glide,
}

/// Whose check: a row's (an album row's is its first message's), or one
/// album item's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CheckOf {
    Row(i64),
    Tile(i64),
}

/// Selection mode motion: the checks fading in over every row, the top
/// bar swapping to its buttons, and each check filling on selection.
#[derive(Debug)]
pub(crate) struct SelectionFx {
    mode: Glide,
    bar: Glide,
    last_change: Instant,
    /// By chat and check: message ids repeat across chats, and a fade
    /// can outlast a switch of chat.
    checks: HashMap<(i64, CheckOf), CheckAnim>,
    /// The count shown on the buttons while the bar slides away.
    pub(crate) last_count: usize,
}

impl SelectionFx {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            mode: Glide::settled(0., now, linear),
            bar: Glide::settled(0., now, ease_out_circ),
            last_change: now,
            checks: HashMap::new(),
            last_count: 0,
        }
    }

    /// Follow whether selection mode is on. Idempotent within a frame.
    pub(crate) fn sync_mode(&mut self, on: bool, animate: bool, now: Instant) {
        let to = if on { 1. } else { 0. };
        if self.mode.target() != to {
            self.last_change = now;
        }
        self.mode.go(to, SELECTION_MODE_DURATION, animate, now);
        self.bar.go(to, SELECTION_BAR_DURATION, animate, now);
        if !on && !self.moving(now) {
            self.checks.clear();
        }
    }

    /// Check circles' opacity (and bubble slide), `0..=1`.
    pub(crate) fn mode(&self, now: Instant) -> f32 {
        self.mode.value(now)
    }

    /// Top bar slide, `0` (normal header) to `1` (selection buttons).
    pub(crate) fn bar(&self, now: Instant) -> f32 {
        self.bar.value(now)
    }

    /// Checked-progress of one check, `0..=1`, starting a fill or an
    /// un-fill when its state changed since the last frame. A check seen
    /// for the first time animates only right after selection mode began.
    pub(crate) fn check(
        &mut self,
        chat: i64,
        id: CheckOf,
        selected: bool,
        animate: bool,
        now: Instant,
    ) -> f32 {
        let target = if selected { 1. } else { 0. };
        let fresh_mode = elapsed_since(self.last_change, now) < Duration::from_millis(400);
        let entry = self.checks.entry((chat, id)).or_insert_with(|| CheckAnim {
            checked: false,
            glide: Glide::settled(
                if selected && !(animate && fresh_mode) {
                    1.
                } else {
                    0.
                },
                now,
                linear,
            ),
        });
        if entry.checked != selected {
            entry.checked = selected;
            entry.glide.go(target, CHECK_DURATION, animate, now);
        }
        entry.glide.value(now)
    }

    /// Anything still moving, so the frame clock keeps ticking.
    pub(crate) fn moving(&self, now: Instant) -> bool {
        self.mode.animating(now)
            || self.bar.animating(now)
            || self.checks.values().any(|c| c.glide.animating(now))
    }
}

/// Everything the history motion needs, held by the app in one field.
pub(crate) struct MotionState {
    pub(crate) reveal: Cell<Option<Reveal>>,
    /// Painted height of the rows from `Reveal::first_row` on; written by a
    /// canvas after the rows paint, `0` while unknown.
    pub(crate) reveal_measure: Rc<Cell<f32>>,
    /// Whether the history's rows fill the viewport (set while painting).
    pub(crate) list_fills: Rc<Cell<bool>>,
    pub(crate) selection: RefCell<SelectionFx>,
}

impl Default for MotionState {
    fn default() -> Self {
        Self {
            reveal: Cell::new(None),
            reveal_measure: Rc::new(Cell::new(0.)),
            list_fills: Rc::new(Cell::new(true)),
            selection: RefCell::new(SelectionFx::new(Instant::now())),
        }
    }
}

impl MotionState {
    /// Start (or extend) a reveal of rows from `first_row`.
    pub(crate) fn start_reveal(&self, first_row: usize, now: Instant) {
        if interface_animations_off() {
            return;
        }
        let carry = self.reveal.get().map_or(0., |r| {
            reveal_shift(elapsed_since(r.started, now), self.reveal_total(&r))
        });
        self.reveal.set(Some(Reveal {
            started: now,
            first_row,
            carry,
        }));
        self.reveal_measure.set(0.);
    }

    fn reveal_total(&self, reveal: &Reveal) -> f32 {
        let measured = self.reveal_measure.get();
        reveal.carry
            + if measured > 0. {
                measured
            } else {
                REVEAL_HEIGHT_GUESS
            }
    }

    /// `(shift, extra)` for the history viewport right now: the content
    /// sits `shift` px below its settled place inside a viewport made
    /// `extra` px taller. `None` when nothing is revealing.
    pub(crate) fn reveal_now(&self, now: Instant) -> Option<(f32, f32)> {
        let reveal = self.reveal.get()?;
        if !reveal_active(elapsed_since(reveal.started, now)) {
            self.reveal.set(None);
            return None;
        }
        let total = self.reveal_total(&reveal);
        Some((
            reveal_shift(elapsed_since(reveal.started, now), total),
            total,
        ))
    }

    pub(crate) fn cancel_reveal(&self) {
        self.reveal.set(None);
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::motion::{
        CheckOf, Glide, MotionCurve, MotionState, PULSE_ARRIVE_DURATION, PULSE_HOLD_DURATION,
        PULSE_RELEASE_DURATION, PULSE_STATIC_HOLD_DURATION, PulseMotion, REVEAL_DURATION,
        RevealMotion, SELECTION_MODE_DURATION, SELECTION_OFFSET, ScalarMotion, SelectionFx,
        bubble_slide, ease_in_out_cubic, ease_out_circ, ease_out_cubic, lerp, linear, progress,
        reveal_active, reveal_shift,
    };
    use quill::clock::Instant;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn curves_match_tdesktop_endpoints() {
        for f in [ease_out_circ, linear] {
            assert!(f(0.).abs() < 1e-6);
            assert!((f(1.) - 1.).abs() < 1e-6);
            assert!(f(-1.).abs() < 1e-6);
            assert!((f(2.) - 1.).abs() < 1e-6);
        }
        // sqrt(1 - (t-1)^2) at t = .5 is sqrt(.75).
        assert!((ease_out_circ(0.5) - 0.75_f32.sqrt()).abs() < 1e-6);
    }

    #[test]
    fn progress_clamps_and_handles_zero() {
        assert_eq!(progress(ms(75), ms(150)), 0.5);
        assert_eq!(progress(ms(500), ms(150)), 1.);
        assert_eq!(progress(ms(5), Duration::ZERO), 1.);
    }

    #[test]
    fn reveal_rises_into_place_in_150ms() {
        assert_eq!(reveal_shift(ms(0), 80.), 80.);
        assert_eq!(reveal_shift(REVEAL_DURATION, 80.), 0.);
        // easeOutCirc front-loads the motion: past halfway at 1/3 of the time.
        assert!(reveal_shift(ms(50), 80.) < 40.);
        let mut last = f32::MAX;
        for t in (0..=150).step_by(10) {
            let s = reveal_shift(ms(t), 80.);
            assert!(s <= last);
            last = s;
        }
        assert!(reveal_active(ms(149)));
        assert!(!reveal_active(ms(150)));
    }

    #[test]
    fn glide_reverses_from_where_it_is() {
        let t0 = Instant::now();
        let mut g = Glide::settled(0., t0, linear);
        g.go(1., SELECTION_MODE_DURATION, true, t0);
        assert!(g.animating(t0 + ms(60)));
        assert!((g.value(t0 + ms(60)) - 0.5).abs() < 1e-3);
        // Reversing halfway takes half the time.
        g.go(0., SELECTION_MODE_DURATION, true, t0 + ms(60));
        assert!((g.value(t0 + ms(60)) - 0.5).abs() < 1e-3);
        assert!(g.animating(t0 + ms(119)));
        assert!(!g.animating(t0 + ms(121)));
        assert_eq!(g.value(t0 + ms(200)), 0.);
        // Asking for the same target again is a no-op.
        g.go(0., SELECTION_MODE_DURATION, true, t0 + ms(300));
        assert!(!g.animating(t0 + ms(300)));
    }

    #[test]
    fn glide_snaps_when_not_animating() {
        let t0 = Instant::now();
        let mut g = Glide::settled(0., t0, linear);
        g.go(1., SELECTION_MODE_DURATION, false, t0);
        assert_eq!(g.value(t0), 1.);
        assert!(!g.animating(t0));
    }

    #[test]
    fn bubble_slides_the_whole_gutter() {
        assert_eq!(bubble_slide(0.), 0.);
        assert_eq!(bubble_slide(1.), SELECTION_OFFSET);
    }

    #[test]
    fn selection_fx_follows_mode_and_checks() {
        let t0 = Instant::now();
        let mut fx = SelectionFx::new(t0);
        assert_eq!(fx.mode(t0), 0.);
        fx.sync_mode(true, true, t0);
        assert!(fx.moving(t0 + ms(10)));
        assert!((fx.mode(t0 + ms(60)) - 0.5).abs() < 1e-3);
        // The bar uses easeOutCirc over 150 ms.
        assert!((fx.bar(t0 + ms(75)) - ease_out_circ(0.5)).abs() < 1e-3);
        assert_eq!(fx.mode(t0 + ms(200)), 1.);
        assert!(!fx.moving(t0 + ms(200)));

        // The first message selected right as the mode starts fills in.
        let p = fx.check(1, CheckOf::Row(7), true, true, t0 + ms(1));
        assert_eq!(p, 0.);
        assert!((fx.check(1, CheckOf::Row(7), true, true, t0 + ms(81)) - 0.5).abs() < 1e-2);
        assert_eq!(fx.check(1, CheckOf::Row(7), true, true, t0 + ms(300)), 1.);
        // Unselecting runs the fill backwards.
        let _ = fx.check(1, CheckOf::Row(7), false, true, t0 + ms(400));
        assert!((fx.check(1, CheckOf::Row(7), false, true, t0 + ms(480)) - 0.5).abs() < 1e-2);
        assert_eq!(fx.check(1, CheckOf::Row(7), false, true, t0 + ms(700)), 0.);
        // A row first seen well after the mode began snaps to its state.
        assert_eq!(fx.check(1, CheckOf::Row(9), true, true, t0 + ms(900)), 1.);
        // An inactive window snaps too.
        assert_eq!(fx.check(1, CheckOf::Row(11), true, false, t0 + ms(901)), 1.);

        // The same message id in another chat has no state of its own yet.
        assert_eq!(fx.check(2, CheckOf::Row(9), false, true, t0 + ms(950)), 0.);
        assert_eq!(fx.check(1, CheckOf::Row(9), true, true, t0 + ms(950)), 1.);
        // An album item's own check is not its row's.
        assert_eq!(fx.check(1, CheckOf::Tile(9), false, true, t0 + ms(950)), 0.);

        // Leaving the mode fades back and forgets the rows once settled.
        fx.sync_mode(false, true, t0 + ms(1000));
        assert!(fx.moving(t0 + ms(1010)));
        fx.sync_mode(false, true, t0 + ms(1200));
        assert!(fx.checks.is_empty());
        assert_eq!(fx.mode(t0 + ms(1200)), 0.);
    }

    #[test]
    fn inactive_window_snaps_selection_mode() {
        let t0 = Instant::now();
        let mut fx = SelectionFx::new(t0);
        fx.sync_mode(true, false, t0);
        assert_eq!(fx.mode(t0), 1.);
        assert_eq!(fx.bar(t0), 1.);
        assert!(!fx.moving(t0));
    }

    #[test]
    fn reveal_state_measures_extends_and_expires() {
        let t0 = Instant::now();
        let motion = MotionState::default();
        assert_eq!(motion.reveal_now(t0), None);
        motion.start_reveal(10, t0);
        // Unknown height: the guess stands in.
        let (shift, extra) = motion.reveal_now(t0).unwrap();
        assert_eq!(shift, extra);
        assert_eq!(extra, 56.);
        // The real height replaces it once painted.
        motion.reveal_measure.set(80.);
        let (_, extra) = motion.reveal_now(t0 + ms(10)).unwrap();
        assert_eq!(extra, 80.);
        // A second arrival mid-way carries over what was left.
        let left = 80. * (1. - ease_out_circ(0.5));
        motion.start_reveal(11, t0 + ms(75));
        motion.reveal_measure.set(40.);
        let (shift, extra) = motion.reveal_now(t0 + ms(75)).unwrap();
        assert!((extra - (left + 40.)).abs() < 1e-3);
        assert!((shift - extra).abs() < 1e-3);
        assert_eq!(motion.reveal_now(t0 + ms(75) + REVEAL_DURATION), None);
        assert_eq!(motion.reveal_now(t0 + ms(75)), None);
    }

    #[test]
    fn shared_curves_and_lerp_satisfy_endpoints_and_monotonicity() {
        for f in [ease_out_cubic, ease_in_out_cubic] {
            assert!(f(-0.5).abs() < 1e-6);
            assert!(f(0.0).abs() < 1e-6);
            assert!((f(1.0) - 1.0).abs() < 1e-6);
            assert!((f(1.5) - 1.0).abs() < 1e-6);
        }
        assert!(ease_out_cubic(0.5) > 0.85);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(lerp(10.0, 30.0, -1.0), 10.0);
        assert_eq!(lerp(10.0, 30.0, 0.25), 15.0);
        assert_eq!(lerp(10.0, 30.0, 2.0), 30.0);
    }

    #[test]
    fn scalar_motion_glides_reverses_snaps_and_stops_cleanly() {
        let t0 = Instant::now();
        let mut scalar = ScalarMotion::settled(0.0);
        assert!(!scalar.is_moving());
        scalar.go(100.0, ms(200), MotionCurve::EaseOutCubic, true, t0);
        assert!(scalar.is_moving());

        let s_mid = scalar.sample(true, t0 + ms(100));
        assert!(s_mid.active);
        assert!(s_mid.value > 80.0 && s_mid.value < 100.0);

        // Mid-flight reversal starts continuously from current value with proportional duration.
        scalar.go(0.0, ms(200), MotionCurve::EaseOutCubic, true, t0 + ms(100));
        let s_rev = scalar.sample(true, t0 + ms(100));
        assert!(s_rev.active);
        assert!((s_rev.value - s_mid.value).abs() < 1e-3);

        let s_done = scalar.sample(true, t0 + ms(320));
        assert!(!s_done.active);
        assert_eq!(s_done.value, 0.0);
        assert!(!scalar.is_moving());

        // Reduced motion / animate=false snaps immediately and cancels motion.
        scalar.go(
            40.0,
            ms(200),
            MotionCurve::EaseOutCubic,
            false,
            t0 + ms(400),
        );
        assert!(!scalar.is_moving());
        assert_eq!(scalar.sample(false, t0 + ms(400)).value, 40.0);

        scalar.go(80.0, ms(200), MotionCurve::EaseOutCubic, true, t0 + ms(410));
        assert!(scalar.is_moving());
        let snapped = scalar.sample(false, t0 + ms(430));
        assert!(!snapped.active);
        assert_eq!(snapped.value, 80.0);
        assert!(!scalar.is_moving());
    }

    #[test]
    fn reveal_motion_triggers_completes_and_respects_reduced_motion() {
        let t0 = Instant::now();
        let mut reveal = RevealMotion::Settled;
        assert!(!reveal.sample(true, t0).active);

        reveal.trigger(ms(160), MotionCurve::EaseOutCubic, 1.0, true, t0);
        let mid = reveal.sample(true, t0 + ms(80));
        assert!(mid.active);
        assert!(mid.eased > 0.8 && mid.eased < 1.0);
        assert_eq!(mid.direction, 1.0);

        let done = reveal.sample(true, t0 + ms(160));
        assert!(!done.active);
        assert_eq!(done.eased, 1.0);
        assert_eq!(reveal, RevealMotion::Settled);

        reveal.trigger(
            ms(160),
            MotionCurve::EaseOutCubic,
            -1.0,
            false,
            t0 + ms(200),
        );
        assert_eq!(reveal, RevealMotion::Settled);
    }

    #[test]
    fn pulse_motion_blooms_holds_fades_and_falls_back_to_static_without_ticks() {
        let t0 = Instant::now();
        let mut pulse = PulseMotion::start(
            true,
            t0,
            PULSE_ARRIVE_DURATION,
            PULSE_HOLD_DURATION,
            PULSE_RELEASE_DURATION,
            PULSE_STATIC_HOLD_DURATION,
        );
        let at_start = pulse.sample(true, t0);
        assert!(at_start.active && at_start.needs_tick && at_start.intensity == 0.0);

        let blooming = pulse.sample(true, t0 + ms(80));
        assert!(blooming.active && blooming.needs_tick);
        assert!(blooming.intensity > 0.5 && blooming.intensity < 1.0);

        let held = pulse.sample(true, t0 + PULSE_ARRIVE_DURATION + ms(100));
        assert!(held.active && held.needs_tick);
        assert_eq!(held.intensity, 1.0);

        let fading = pulse.sample(
            true,
            t0 + PULSE_ARRIVE_DURATION + PULSE_HOLD_DURATION + ms(550),
        );
        assert!(fading.active && fading.needs_tick);
        assert!(fading.intensity > 0.0 && fading.intensity < 0.25);

        let total = PULSE_ARRIVE_DURATION + PULSE_HOLD_DURATION + PULSE_RELEASE_DURATION;
        let done = pulse.sample(true, t0 + total);
        assert!(!done.active && !done.needs_tick && done.intensity == 0.0);
        assert_eq!(pulse, PulseMotion::Idle);

        // Reduced motion uses a static highlight with zero animation tick demand.
        let mut reduced = PulseMotion::start(
            false,
            t0,
            PULSE_ARRIVE_DURATION,
            PULSE_HOLD_DURATION,
            PULSE_RELEASE_DURATION,
            PULSE_STATIC_HOLD_DURATION,
        );
        let static_sample = reduced.sample(false, t0 + ms(100));
        assert!(static_sample.active);
        assert!(!static_sample.needs_tick);
        assert!(static_sample.intensity > 0.0);

        let expired = reduced.sample(false, t0 + PULSE_STATIC_HOLD_DURATION);
        assert!(!expired.active && !expired.needs_tick);
        assert_eq!(reduced, PulseMotion::Idle);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "ui_motion_tests.rs"]
mod ui_motion_tests;
