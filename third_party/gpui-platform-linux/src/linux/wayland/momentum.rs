// QUILL: inertial (kinetic) touchpad scrolling. Wayland compositors pass
// finger scrolling through as it happens and leave the coast after the
// fingers lift to the client: GTK coasts in `GtkKineticScrolling`, Chromium
// in `ui::FlingCurve`. Without one a list stops dead the moment the fingers
// leave the touchpad.
//
// `Momentum` follows one finger scroll. It keeps the recent motion, turns it
// into a velocity when the fingers lift (`wl_pointer.axis_stop`), then hands
// out the coast step by step along Chromium's fling curve, so a list coasts
// the way it does in a Chromium browser on the same touchpad. It holds no
// Wayland objects and reads no clock: `client.rs` feeds it the protocol's
// events and the current `Instant`, and owns the timer that drives the coast
// (`T`, a calloop registration there), which every way out of the coast hands
// back to be removed.

use std::time::Instant;

use gpui::{Point, point};

/// Motion older than this before the latest event doesn't count toward the
/// lift-off velocity.
const VELOCITY_WINDOW_MS: u32 = 60;
/// Fingers that rested this long before lifting off don't fling.
const MAX_REST_MS: u32 = 50;
/// Slowest lift-off that coasts, in compositor scroll units per second.
const MIN_FLING_SPEED: f64 = 50.;

pub(super) enum Momentum<T> {
    Idle,
    /// Fingers on the touchpad: the motion of the last `VELOCITY_WINDOW_MS`,
    /// as (event time in ms, delta in compositor scroll units).
    Tracking(Vec<(u32, Point<f32>)>),
    Coasting { fling: Fling, timer: T },
}

impl<T> Default for Momentum<T> {
    fn default() -> Self {
        Self::Idle
    }
}

/// What a coast step dispatches: the scroll delta, and whether the coast
/// goes on after it.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Scroll(Point<f32>),
    Last(Point<f32>),
}

impl<T> Momentum<T> {
    /// The fingers are on the touchpad and moved since they came down.
    pub(super) fn is_tracking(&self) -> bool {
        matches!(self, Self::Tracking(_))
    }

    /// Finger motion. A coast in progress stops: the fingers are moving the
    /// list again. Returns the coast's timer to remove.
    pub(super) fn motion(&mut self, time: u32, delta: Point<f32>) -> Option<T> {
        let timer = match self {
            Self::Tracking(_) => None,
            Self::Idle | Self::Coasting { .. } => {
                let timer = self.cancel();
                *self = Self::Tracking(Vec::new());
                timer
            }
        };
        if let Self::Tracking(samples) = self {
            samples.retain(|(at, _)| time.wrapping_sub(*at) <= VELOCITY_WINDOW_MS);
            samples.push((time, delta));
        }
        timer
    }

    /// The fingers lifted at `time`. Returns the fling to coast, if the
    /// motion before it was fast enough; then `coast` hands over its timer.
    /// A compositor stops each axis on its own, so only the first stop after
    /// motion can fling.
    pub(super) fn lift(&mut self, time: u32, now: Instant) -> Option<Fling> {
        let Self::Tracking(samples) = std::mem::replace(self, Self::Idle) else {
            return None;
        };
        Fling::from_samples(&samples, time, now)
    }

    pub(super) fn coast(&mut self, fling: Fling, timer: T) {
        *self = Self::Coasting { fling, timer };
    }

    /// Fingers back on the touchpad, a click, or a wheel: the coast ends where
    /// it is. Returns its timer to remove. A scroll in progress is left alone:
    /// fingers that pause mid-swipe report a hold, and the gesture still has
    /// to end when they lift.
    pub(super) fn cancel(&mut self) -> Option<T> {
        if !matches!(self, Self::Coasting { .. }) {
            return None;
        }
        match std::mem::replace(self, Self::Idle) {
            Self::Coasting { timer, .. } => Some(timer),
            Self::Idle | Self::Tracking(_) => None,
        }
    }

    /// The pointer left the surface: drop any coast timer and abandon any
    /// scroll in progress, returning whether a scroll was being tracked and
    /// any coast timer to remove.
    pub(super) fn reset(&mut self) -> (bool, Option<T>) {
        match std::mem::replace(self, Self::Idle) {
            Self::Idle => (false, None),
            Self::Tracking(_) => (true, None),
            Self::Coasting { timer, .. } => (false, Some(timer)),
        }
    }

    /// The coast's next step at `now`, in compositor scroll units. `None`
    /// when not coasting. After a `Step::Last` the momentum is idle.
    pub(super) fn step(&mut self, now: Instant) -> Option<Step> {
        let Self::Coasting { fling, .. } = self else {
            return None;
        };
        let step = fling.step(now);
        if matches!(step, Step::Last(_)) {
            *self = Self::Idle;
        }
        Some(step)
    }
}

/// QUILL: where a frame's finger scroll sits in the touchpad gesture. Phases
/// delimit a gesture on platforms that have them (macOS); the row swipes
/// (reply, chat actions, back) need them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Begins,
    Ends,
    /// Fingers came down, moved and lifted within one frame.
    BeginsAndEnds,
}

impl Edge {
    /// The frame's edge so far, with `next` added.
    pub(super) fn add(edge: Option<Self>, next: Self) -> Self {
        match edge {
            None => next,
            Some(edge) if edge == next => edge,
            Some(_) => Self::BeginsAndEnds,
        }
    }

    pub(super) fn begins(self) -> bool {
        matches!(self, Self::Begins | Self::BeginsAndEnds)
    }

    pub(super) fn ends(self) -> bool {
        matches!(self, Self::Ends | Self::BeginsAndEnds)
    }
}

// Chromium's touchpad fling curve, ui/events/gestures/fling_curve.cc
// (BSD-style license): the speed falls off exponentially plus a constant
// drag, and the coast ends where the speed reaches zero. Units are compositor
// scroll units and seconds.
const CURVE_ALPHA: f64 = -5707.62;
const CURVE_BETA: f64 = 172.;
const CURVE_GAMMA: f64 = 3.7;

fn curve_position(t: f64) -> f64 {
    CURVE_ALPHA * (-CURVE_GAMMA * t).exp() - CURVE_BETA * t - CURVE_ALPHA
}

fn curve_velocity(t: f64) -> f64 {
    -CURVE_ALPHA * CURVE_GAMMA * (-CURVE_GAMMA * t).exp() - CURVE_BETA
}

fn curve_time_at_velocity(v: f64) -> f64 {
    -((v + CURVE_BETA) / (-CURVE_ALPHA * CURVE_GAMMA)).ln() / CURVE_GAMMA
}

/// One coast along the curve, from the lift-off velocity.
#[derive(Debug)]
pub(super) struct Fling {
    started: Instant,
    /// Where on the curve the lift-off speed sits, in seconds.
    time_offset: f64,
    position_offset: f64,
    /// Per-axis share of the curve's distance (Chromium's displacement ratio).
    ratio: Point<f64>,
    /// Distance handed out so far, in curve units.
    emitted: f64,
}

impl Fling {
    fn from_samples(samples: &[(u32, Point<f32>)], lift: u32, now: Instant) -> Option<Self> {
        let (first, last) = (samples.first()?, samples.last()?);
        if samples.len() < 2 || lift.wrapping_sub(last.0) > MAX_REST_MS {
            return None;
        }
        // The speed while the fingers moved. Each event carries about one
        // event interval of motion, so the span gets one more interval; the
        // rest between the last motion and the lift isn't motion and doesn't
        // count.
        let span = f64::from(last.0.wrapping_sub(first.0));
        let span = (span + span / (samples.len() - 1) as f64).max(4.) / 1000.;
        let (dx, dy) = samples.iter().fold((0., 0.), |(x, y), (_, d)| {
            (x + f64::from(d.x), y + f64::from(d.y))
        });
        Self::new(point(dx / span, dy / span), now)
    }

    /// Chromium's `FlingCurve` constructor, for a velocity in units per second.
    fn new(velocity: Point<f64>, now: Instant) -> Option<Self> {
        let max_speed = velocity.x.abs().max(velocity.y.abs());
        if !velocity.x.is_finite() || !velocity.y.is_finite() || max_speed < MIN_FLING_SPEED {
            return None;
        }
        let start_speed = max_speed.min(curve_velocity(0.));
        let time_offset = curve_time_at_velocity(start_speed);
        Some(Self {
            started: now,
            time_offset,
            position_offset: curve_position(time_offset),
            ratio: point(velocity.x / max_speed, velocity.y / max_speed),
            emitted: 0.,
        })
    }

    fn step(&mut self, now: Instant) -> Step {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f64();
        let end = curve_time_at_velocity(0.);
        let t = (self.time_offset + elapsed).min(end);
        let distance = curve_position(t) - self.position_offset;
        let step = distance - self.emitted;
        self.emitted = distance;
        let delta = point((step * self.ratio.x) as f32, (step * self.ratio.y) as f32);
        if t >= end { Step::Last(delta) } else { Step::Scroll(delta) }
    }

    #[cfg(test)]
    fn duration(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f64(curve_time_at_velocity(0.) - self.time_offset)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn tracked(events: &[(u32, f32)]) -> Momentum<u8> {
        let mut momentum = Momentum::default();
        for &(time, dy) in events {
            assert_eq!(momentum.motion(time, point(0., dy)), None);
        }
        momentum
    }

    // An evenly paced swipe: 6 events 8 ms apart, 10 units each.
    const SWIPE: [(u32, f32); 6] = [(100, 10.), (108, 10.), (116, 10.), (124, 10.), (132, 10.), (140, 10.)];

    fn coast_total(momentum: &mut Momentum<u8>, start: Instant, tick: Duration) -> (f32, usize) {
        let (mut total, mut steps, mut at) = (0., 0, start);
        loop {
            at += tick;
            steps += 1;
            match momentum.step(at) {
                Some(Step::Scroll(d)) => total += d.y,
                Some(Step::Last(d)) => return (total + d.y, steps),
                None => panic!("not coasting"),
            }
        }
    }

    #[test]
    fn swipe_lift_off_velocity_is_the_motion_speed() {
        let now = Instant::now();
        let fling = Fling::from_samples(&SWIPE.map(|(t, d)| (t, point(0., d))), 142, now)
            .expect("fast swipe flings");
        // 60 units over 6 events at 8 ms: 1250 units/s, below the curve's cap.
        let speed = curve_velocity(fling.time_offset);
        assert!((speed - 1250.).abs() < 1., "speed {speed}");
        assert_eq!(fling.ratio, point(0., 1.));
    }

    #[test]
    fn coast_follows_the_curve_and_ends() {
        let now = Instant::now();
        let mut momentum = tracked(&SWIPE);
        let fling = momentum.lift(142, now).expect("fast swipe flings");
        let duration = fling.duration();
        momentum.coast(fling, 7);
        let (total, steps) = coast_total(&mut momentum, now, Duration::from_millis(2));
        // The whole remaining curve from 1250 units/s.
        let t0 = curve_time_at_velocity(1250.);
        let expected = curve_position(curve_time_at_velocity(0.)) - curve_position(t0);
        assert!((f64::from(total) - expected).abs() < 1., "{total} vs {expected}");
        assert!(steps as f64 * 2. >= duration.as_secs_f64() * 1000.);
        assert!(matches!(momentum, Momentum::Idle));
    }

    #[test]
    fn coast_distance_does_not_depend_on_the_tick() {
        let now = Instant::now();
        let mut fine = tracked(&SWIPE);
        let fling = fine.lift(142, now).expect("flings");
        fine.coast(fling, 0);
        let mut coarse = tracked(&SWIPE);
        let fling = coarse.lift(142, now).expect("flings");
        coarse.coast(fling, 0);
        let (a, _) = coast_total(&mut fine, now, Duration::from_millis(2));
        let (b, _) = coast_total(&mut coarse, now, Duration::from_micros(16_667));
        assert!((a - b).abs() < 0.01, "{a} vs {b}");
    }

    #[test]
    fn only_the_first_axis_stop_flings() {
        let now = Instant::now();
        let mut momentum = tracked(&SWIPE);
        assert!(momentum.lift(142, now).is_some());
        // The horizontal axis's stop right after finds nothing to fling.
        assert!(momentum.lift(142, now).is_none());
    }

    #[test]
    fn resting_fingers_or_slow_motion_do_not_fling() {
        let now = Instant::now();
        assert!(tracked(&SWIPE).lift(140 + MAX_REST_MS + 1, now).is_none());
        let slow = [(100, 0.1), (108, 0.1), (116, 0.1)];
        assert!(tracked(&slow).lift(118, now).is_none());
        assert!(tracked(&[(100, 10.)]).lift(101, now).is_none());
    }

    #[test]
    fn old_motion_leaves_the_velocity_window() {
        let now = Instant::now();
        // A slow start, then a fast flick: only the flick counts.
        let mut momentum = tracked(&[(0, 0.5), (8, 0.5), (16, 0.5)]);
        for (t, d) in SWIPE.map(|(t, d)| (t + 100, d)) {
            momentum.motion(t, point(0., d));
        }
        let fling = momentum.lift(242, now).expect("flick flings");
        assert!((curve_velocity(fling.time_offset) - 1250.).abs() < 1.);
    }

    #[test]
    fn cancel_and_new_motion_hand_back_the_timer() {
        let now = Instant::now();
        let mut momentum = tracked(&SWIPE);
        let fling = momentum.lift(142, now).expect("flings");
        momentum.coast(fling, 3);
        assert_eq!(momentum.cancel(), Some(3));
        assert_eq!(momentum.step(now), None);

        let mut momentum = tracked(&SWIPE);
        let fling = momentum.lift(142, now).expect("flings");
        momentum.coast(fling, 4);
        assert_eq!(momentum.motion(500, point(0., 1.)), Some(4));
        assert!(matches!(momentum, Momentum::Tracking(_)));
    }

    #[test]
    fn a_frame_can_begin_and_end_a_gesture() {
        assert_eq!(Edge::add(None, Edge::Begins), Edge::Begins);
        assert_eq!(Edge::add(Some(Edge::Begins), Edge::Begins), Edge::Begins);
        let both = Edge::add(Some(Edge::Begins), Edge::Ends);
        assert_eq!(both, Edge::BeginsAndEnds);
        assert!(both.begins() && both.ends());
        assert!(!Edge::Ends.begins());
    }

    #[test]
    fn a_pause_mid_swipe_keeps_the_scroll_going() {
        let now = Instant::now();
        let mut momentum = tracked(&SWIPE);
        // A hold reported while the fingers pause, or a stray click.
        assert_eq!(momentum.cancel(), None);
        assert!(momentum.is_tracking());
        assert!(momentum.lift(142, now).is_some());
    }

    #[test]
    fn diagonal_fling_keeps_its_direction() {
        let now = Instant::now();
        let fling = Fling::new(point(-600., 300.), now).expect("flings");
        assert_eq!(fling.ratio, point(-1., 0.5));
    }

    #[test]
    fn speed_above_curve_cap_preserves_cap_and_normalized_ratio() {
        let now = Instant::now();
        let cap = curve_velocity(0.);
        let expected_total = curve_position(curve_time_at_velocity(0.)) - curve_position(0.);

        // Single-axis overspeed: ratio must stay within [-1, 1] and distance matches the cap.
        let fling = Fling::new(point(0., cap * 2.5), now).expect("overspeed flings");
        assert_eq!(fling.ratio, point(0., 1.));
        assert_eq!(fling.time_offset, 0.);
        let mut momentum = Momentum::<u8>::default();
        momentum.coast(fling, 0);
        let (total, _) = coast_total(&mut momentum, now, Duration::from_millis(2));
        assert!(
            (f64::from(total) - expected_total).abs() < 1.,
            "{total} vs {expected_total}"
        );

        // Diagonal overspeed: dominant axis is ±1.0 and minor axis is scaled proportionally.
        let fling = Fling::new(point(-cap * 4., cap * 2.), now).expect("diagonal overspeed flings");
        assert_eq!(fling.ratio, point(-1., 0.5));
        assert!(fling.ratio.x.abs() <= 1.0 && fling.ratio.y.abs() <= 1.0);
        let mut momentum = Momentum::<u8>::default();
        momentum.coast(fling, 0);
        let (mut total_x, mut total_y, mut at) = (0.0f32, 0.0f32, now);
        loop {
            at += Duration::from_millis(2);
            match momentum.step(at) {
                Some(Step::Scroll(d)) => {
                    total_x += d.x;
                    total_y += d.y;
                }
                Some(Step::Last(d)) => {
                    total_x += d.x;
                    total_y += d.y;
                    break;
                }
                None => panic!("not coasting"),
            }
        }
        assert!(
            (f64::from(total_x) + expected_total).abs() < 1.,
            "{total_x} vs {}",
            -expected_total
        );
        assert!(
            (f64::from(total_y) - expected_total * 0.5).abs() < 1.,
            "{total_y} vs {}",
            expected_total * 0.5
        );
    }

    #[test]
    fn non_finite_velocities_do_not_fling() {
        let now = Instant::now();
        for velocity in [
            point(f64::NAN, 500.),
            point(500., f64::NAN),
            point(f64::NAN, f64::NAN),
            point(f64::INFINITY, 0.),
            point(0., f64::NEG_INFINITY),
            point(f64::NEG_INFINITY, f64::INFINITY),
        ] {
            assert!(Fling::new(velocity, now).is_none(), "velocity {velocity:?}");
        }
    }

    #[test]
    fn reset_abandons_tracking_and_coast_while_cancel_keeps_tracking() {
        let now = Instant::now();
        let mut momentum = tracked(&SWIPE);
        assert_eq!(momentum.cancel(), None);
        assert!(momentum.is_tracking());
        assert_eq!(momentum.reset(), (true, None));
        assert!(matches!(momentum, Momentum::Idle));
        assert!(!momentum.is_tracking());

        let mut momentum = tracked(&SWIPE);
        let fling = momentum.lift(142, now).expect("flings");
        momentum.coast(fling, 9);
        assert_eq!(momentum.reset(), (false, Some(9)));
        assert!(matches!(momentum, Momentum::Idle));
    }
}
