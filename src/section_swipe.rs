//! Horizontal two-finger trackpad swipes over the history, the chat list
//! and the forum column (pure, no GPUI): a message slides left to be
//! replied to, and a round arrow pulled in from an edge goes back, opens
//! the main menu or changes the folder.
//!
//! The rules are `ui/controls/swipe_handler.cpp` (`SetupSwipeHandler`,
//! wheel branch). The first horizontal travel fixes the direction and asks
//! what it would do there; the gesture then locks horizontal or vertical.
//! A vertical one, or one with nothing to do, is left to the list. Letting
//! go past the threshold runs the target, otherwise the pull springs back.
//! Time is passed in as milliseconds, so every step is deterministic.
#![deny(clippy::indexing_slicing)]

use crate::chat_swipe::{MAX_RATIO, Phase, SLIDE_MS, THRESHOLD, WHEEL_SLOW, exact_translation};

/// `kSwipedBackSpeedRatio`: an arrow needs this share of a row's travel.
const ARROW_SPEED: f32 = 0.35;
/// `kOrientationThreshold`, in slowed units.
const ORIENTATION_MARGIN: f32 = 1.0;
/// `kResetReachedOn`: the reach bounce re-arms below this ratio.
const RESET_REACHED_ON: f32 = 0.95;
/// `kBounceDuration`: the reach animation.
const REACH_MS: u64 = 500;
/// `kBouncePart`: the share of it that grows, and how far; it shrinks back
/// over the same share and then rests.
const BOUNCE_PART: f32 = 0.25;
/// Momentum arrives as moves with no new begin phase. After a swipe was let
/// go it is swallowed until the events pause this long.
const MOMENTUM_GAP_MS: u64 = 300;

/// Which way the fingers move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
}

/// How a swipe shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The row under the fingers slides with them.
    Row,
    /// A round arrow comes in from the edge the fingers move away from.
    Arrow,
}

/// What a swipe in one direction would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer<T> {
    pub target: T,
    pub look: Look,
}

/// What one scroll event asks of the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fed<T> {
    /// The event belongs to a swipe: the list must not scroll.
    pub consumed: bool,
    pub redraw: bool,
    /// The swipe has just passed the threshold.
    pub haptic: bool,
    /// The swipe was let go past the threshold: do this.
    pub fire: Option<T>,
}

impl<T> Fed<T> {
    const NOTHING: Self = Self {
        consumed: false,
        redraw: false,
        haptic: false,
        fire: None,
    };
}

/// The drawing of a pull, or of one springing back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown<T> {
    pub target: T,
    pub look: Look,
    pub direction: Direction,
    /// 0 to 1.
    pub ratio: f32,
    /// How far a sliding row sits from its place, px.
    pub shift: f32,
    /// Extra size of the icon after the threshold was passed, 0 to 0.25.
    pub bounce: f32,
}

#[derive(Debug, Clone, Copy)]
struct Pull<T> {
    offer: Offer<T>,
    direction: Direction,
    /// Slowed travel in `direction` and across it.
    along: f32,
    across: f32,
    /// Where an arrow's ratio counts from. It slides with the pull
    /// (`RatioRange`), so backing off one threshold from any point cancels.
    floor: f32,
    /// When the threshold was passed; `None` below it.
    reached_ms: Option<u64>,
}

impl<T: Copy> Pull<T> {
    fn ratio(&self) -> f32 {
        match self.offer.look {
            Look::Row => (self.along / THRESHOLD).max(0.0),
            Look::Arrow => (self.along / (THRESHOLD * ARROW_SPEED) - self.floor).clamp(0.0, 1.0),
        }
    }

    /// Follow the fingers; `true` when this passes the threshold.
    fn travel(&mut self, along: f32, now: u64) -> bool {
        self.along += along;
        match self.offer.look {
            // A row never goes past its place: backing off further leaves
            // no debt to pull back first.
            Look::Row => self.along = self.along.max(0.0),
            Look::Arrow => {
                let value = self.along / (THRESHOLD * ARROW_SPEED);
                // The range is one wide: keep the value inside it.
                self.floor = self.floor.max(value - 1.0).min(value);
            }
        }
        let ratio = self.ratio();
        match self.reached_ms {
            None if ratio >= 1.0 => {
                self.reached_ms = Some(now);
                true
            }
            Some(_) if ratio < RESET_REACHED_ON => {
                self.reached_ms = None;
                false
            }
            _ => false,
        }
    }

    fn bounce(&self, now: u64) -> f32 {
        self.reached_ms.map_or(0.0, |since| {
            let t = now.saturating_sub(since) as f32 / REACH_MS as f32;
            (if t > BOUNCE_PART {
                BOUNCE_PART * 2.0 - t
            } else {
                t
            })
            .max(0.0)
        })
    }

    fn bouncing(&self, now: u64) -> bool {
        self.reached_ms.is_some_and(|since| {
            (now.saturating_sub(since) as f32) < REACH_MS as f32 * BOUNCE_PART * 2.0
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Stage<T> {
    /// No gesture: a plain wheel and momentum are the list's.
    Idle,
    /// The fingers are down and have not moved sideways yet.
    Began,
    /// The direction is fixed; horizontal or vertical is not.
    Leaning(Pull<T>),
    /// Vertical, or nothing to do that way: the list's until it ends.
    Elsewhere,
    Pulling(Pull<T>),
    /// Let go: what is left of the gesture (momentum) is swallowed.
    Released {
        last_ms: u64,
    },
}

/// A pull going back to its place.
#[derive(Debug, Clone, Copy)]
struct Spring<T> {
    pull: Pull<T>,
    from: f32,
    start_ms: u64,
    duration_ms: u64,
}

impl<T> Spring<T> {
    fn running(&self, now: u64) -> bool {
        now < self.start_ms.saturating_add(self.duration_ms)
    }
}

/// One surface's swipe, and the last one still springing back.
#[derive(Debug, Clone, Copy)]
pub struct SectionSwipe<T> {
    stage: Stage<T>,
    spring: Option<Spring<T>>,
}

impl<T> Default for SectionSwipe<T> {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            spring: None,
        }
    }
}

impl<T: Copy> SectionSwipe<T> {
    /// Feed one precise scroll event with its raw deltas in px (positive
    /// `dx` moves the content right). `offer` is asked when the gesture's
    /// direction is known, and again when the fingers turn back before
    /// the gesture locks.
    pub fn feed(
        &mut self,
        phase: Phase,
        dx: f32,
        dy: f32,
        now: u64,
        offer: impl FnOnce(Direction) -> Option<Offer<T>>,
    ) -> Fed<T> {
        match phase {
            Phase::Started => {
                // The last gesture lost its end: drop it, run nothing.
                let redraw = self.cancel(now);
                self.stage = Stage::Began;
                let fed = self.travel(dx, dy, now, offer);
                Fed {
                    redraw: redraw || fed.redraw,
                    ..fed
                }
            }
            Phase::Moved => self.travel(dx, dy, now, offer),
            Phase::Ended => self.let_go(now),
            Phase::Cancelled => Fed {
                redraw: self.cancel(now),
                ..Fed::NOTHING
            },
        }
    }

    fn travel(
        &mut self,
        dx: f32,
        dy: f32,
        now: u64,
        offer: impl FnOnce(Direction) -> Option<Offer<T>>,
    ) -> Fed<T> {
        if !dx.is_finite() || !dy.is_finite() {
            return Fed::NOTHING;
        }
        match &mut self.stage {
            Stage::Idle | Stage::Elsewhere => Fed::NOTHING,
            Stage::Began => {
                if dx == 0.0 {
                    return Fed::NOTHING;
                }
                let direction = if dx < 0.0 {
                    Direction::Left
                } else {
                    Direction::Right
                };
                // This event only names the direction; its own travel is
                // dropped (`state->delta = QPointF()`).
                self.stage = match offer(direction) {
                    Some(offer) => Stage::Leaning(Pull {
                        offer,
                        direction,
                        along: 0.0,
                        across: 0.0,
                        floor: 0.0,
                        reached_ms: None,
                    }),
                    None => Stage::Elsewhere,
                };
                Fed::NOTHING
            }
            Stage::Leaning(pull) => {
                let mut next = *pull;
                next.along += along(next.direction, dx);
                next.across += dy * WHEEL_SLOW;
                if next.along < 0.0 {
                    // The fingers turned back before the gesture locked:
                    // the other way is asked about, never locked backwards.
                    let direction = match next.direction {
                        Direction::Left => Direction::Right,
                        Direction::Right => Direction::Left,
                    };
                    let Some(offer) = offer(direction) else {
                        self.stage = Stage::Elsewhere;
                        return Fed::NOTHING;
                    };
                    next.offer = offer;
                    next.direction = direction;
                    next.along = -next.along;
                }
                let lead = next.along - next.across.abs();
                if lead > ORIENTATION_MARGIN {
                    // The travel that locked the gesture is the pull's
                    // first: it may pass the threshold already.
                    let travel = std::mem::replace(&mut next.along, 0.0);
                    let haptic = next.travel(travel, now);
                    self.stage = Stage::Pulling(next);
                    return Fed {
                        consumed: true,
                        redraw: true,
                        haptic,
                        fire: None,
                    };
                }
                self.stage = if lead < -ORIENTATION_MARGIN {
                    Stage::Elsewhere
                } else {
                    Stage::Leaning(next)
                };
                Fed::NOTHING
            }
            Stage::Pulling(pull) => {
                let haptic = pull.travel(along(pull.direction, dx), now);
                Fed {
                    consumed: true,
                    redraw: true,
                    haptic,
                    fire: None,
                }
            }
            Stage::Released { last_ms } => {
                if now.saturating_sub(*last_ms) >= MOMENTUM_GAP_MS {
                    self.stage = Stage::Idle;
                    return Fed::NOTHING;
                }
                // A smooth-scrolling mouse has no phases: a purely
                // vertical scroll right after a swipe is the list's, and
                // does not keep the momentum window open.
                if dx == 0.0 && dy != 0.0 {
                    return Fed::NOTHING;
                }
                *last_ms = now;
                Fed {
                    consumed: true,
                    ..Fed::NOTHING
                }
            }
        }
    }

    /// The fingers lifted (`processEnd`).
    fn let_go(&mut self, now: u64) -> Fed<T> {
        let Stage::Pulling(pull) = self.stage else {
            // A second end closes the momentum of a swipe already let go.
            self.stage = Stage::Idle;
            return Fed::NOTHING;
        };
        self.spring_back(pull, now);
        self.stage = Stage::Released { last_ms: now };
        Fed {
            redraw: true,
            fire: (pull.ratio() >= 1.0).then_some(pull.offer.target),
            ..Fed::NOTHING
        }
    }

    /// The gesture is over without running anything: the system took the
    /// touch, or the pointer left the surface. Returns whether a pull was
    /// on screen.
    pub fn cancel(&mut self, now: u64) -> bool {
        let stage = std::mem::replace(&mut self.stage, Stage::Idle);
        let Stage::Pulling(pull) = stage else {
            return false;
        };
        self.spring_back(pull, now);
        true
    }

    fn spring_back(&mut self, pull: Pull<T>, now: u64) {
        let from = pull.ratio().min(MAX_RATIO);
        self.spring = Some(Spring {
            pull,
            from,
            start_ms: now,
            duration_ms: (from.min(1.0) * SLIDE_MS as f32).round() as u64,
        });
    }

    /// Animations are off: nothing springs back.
    pub fn skip_spring(&mut self) {
        self.spring = None;
    }

    /// A pull follows the fingers.
    pub fn pulling(&self) -> bool {
        matches!(self.stage, Stage::Pulling(_))
    }

    /// Frames are needed; a held pull redraws from its events instead.
    pub fn animating(&self, now: u64) -> bool {
        self.spring.as_ref().is_some_and(|s| s.running(now))
            || matches!(&self.stage, Stage::Pulling(pull) if pull.bouncing(now))
    }

    /// What to draw now.
    pub fn shown(&self, now: u64) -> Option<Shown<T>> {
        let (pull, ratio) = match (&self.stage, &self.spring) {
            (Stage::Pulling(pull), _) => (pull, pull.ratio()),
            (_, Some(spring)) if spring.running(now) => {
                let gone = now.saturating_sub(spring.start_ms) as f32;
                let left = 1.0 - gone / spring.duration_ms.max(1) as f32;
                (&spring.pull, spring.from * left)
            }
            _ => return None,
        };
        (ratio > 0.0).then(|| Shown {
            target: pull.offer.target,
            look: pull.offer.look,
            direction: pull.direction,
            ratio: ratio.min(1.0),
            shift: exact_translation(ratio),
            bounce: pull.bounce(now),
        })
    }
}

/// The slowed travel of `dx` in `direction`.
fn along(direction: Direction, dx: f32) -> f32 {
    let dx = match direction {
        Direction::Left => -dx,
        Direction::Right => dx,
    };
    dx * WHEEL_SLOW
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: Offer<u8> = Offer {
        target: 1,
        look: Look::Row,
    };
    const ARROW: Offer<u8> = Offer {
        target: 2,
        look: Look::Arrow,
    };
    /// Raw px to the threshold of a row and of an arrow.
    const ROW_FULL: f32 = THRESHOLD / WHEEL_SLOW;
    const ARROW_FULL: f32 = ROW_FULL * ARROW_SPEED;

    /// Left replies, right goes back.
    fn both(direction: Direction) -> Option<Offer<u8>> {
        Some(match direction {
            Direction::Left => ROW,
            Direction::Right => ARROW,
        })
    }

    /// A gesture locked horizontal with 10 raw px of travel.
    fn locked(dx: f32) -> SectionSwipe<u8> {
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, 0.0, 0.0, 0, both);
        assert!(!swipe.feed(Phase::Moved, dx.signum(), 0.0, 8, both).consumed);
        let step = dx.signum() * 10.0;
        let fed = swipe.feed(Phase::Moved, step, 0.0, 16, both);
        assert!(
            fed.consumed && fed.redraw,
            "the locking event is the pull's"
        );
        assert!(swipe.pulling());
        swipe
    }

    /// Only a left swipe has something to do.
    fn left_only(direction: Direction) -> Option<Offer<u8>> {
        (direction == Direction::Left).then_some(ROW)
    }

    #[test]
    fn a_cancel_before_the_fingers_move_leaves_nothing_armed() {
        // `MayBegin` then `Cancelled`: the fingers rested and lifted.
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, 0.0, 0.0, 0, both);
        assert_eq!(
            swipe.feed(Phase::Cancelled, 0.0, 0.0, 8, both),
            Fed::NOTHING
        );
        // A phaseless smooth-scroll mouse later never swipes.
        for t in 2..10 {
            assert!(!swipe.feed(Phase::Moved, -100.0, 0.0, t * 8, both).consumed);
        }
        assert!(!swipe.pulling());
        assert_eq!(swipe.shown(80), None);
    }

    #[test]
    fn a_cancel_mid_pull_springs_back_and_frees_the_wheel() {
        let mut swipe = locked(-1.0);
        swipe.feed(Phase::Moved, -ROW_FULL, 0.0, 24, both);
        let fed = swipe.feed(Phase::Cancelled, 0.0, 0.0, 32, both);
        assert!(fed.redraw && !fed.consumed && fed.fire.is_none());
        assert!(!swipe.pulling());
        assert!(swipe.animating(40), "the row springs back");
        assert!(!swipe.feed(Phase::Moved, -50.0, 0.0, 48, both).consumed);
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 56, both).fire, None);
    }

    #[test]
    fn turning_back_before_the_lock_asks_the_other_way() {
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, 0.0, 0.0, 0, both);
        swipe.feed(Phase::Moved, -1.0, 0.0, 8, both);
        let fed = swipe.feed(Phase::Moved, 20.0, 0.0, 16, both);
        assert!(fed.consumed && fed.redraw);
        let shown = swipe.shown(16).unwrap();
        assert_eq!((shown.direction, shown.target), (Direction::Right, 2));
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 32, both).fire, Some(2));
    }

    #[test]
    fn turning_back_to_nothing_leaves_the_gesture_to_the_list() {
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, 0.0, 0.0, 0, left_only);
        swipe.feed(Phase::Moved, -1.0, 0.0, 8, left_only);
        for t in 2..10 {
            let fed = swipe.feed(Phase::Moved, 50.0, 0.0, t * 8, left_only);
            assert_eq!(fed, Fed::NOTHING);
        }
        assert!(!swipe.pulling());
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 90, left_only).fire, None);
    }

    #[test]
    fn one_fast_event_locks_and_passes_the_threshold_at_once() {
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, 0.0, 0.0, 0, both);
        swipe.feed(Phase::Moved, -1.0, 0.0, 8, both);
        let fed = swipe.feed(Phase::Moved, -ROW_FULL * 1.5, 0.0, 16, both);
        assert!(fed.consumed && fed.redraw && fed.haptic);
        assert!(swipe.animating(16), "the reach bounce runs");
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 24, both).fire, Some(1));
    }

    #[test]
    fn an_arrow_locked_past_the_threshold_counts_back_off_from_there() {
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, 0.0, 0.0, 0, both);
        swipe.feed(Phase::Moved, 1.0, 0.0, 8, both);
        assert!(
            swipe
                .feed(Phase::Moved, ARROW_FULL * 6.0, 0.0, 16, both)
                .haptic
        );
        swipe.feed(Phase::Moved, -ARROW_FULL * 0.5, 0.0, 24, both);
        let ratio = swipe.shown(24).unwrap().ratio;
        assert!((ratio - 0.5).abs() < 1e-3, "{ratio}");
    }

    #[test]
    fn a_row_pushed_past_its_place_owes_nothing() {
        let mut swipe = locked(-1.0);
        swipe.feed(Phase::Moved, ROW_FULL * 2.0, 0.0, 24, both);
        assert_eq!(swipe.shown(24), None);
        swipe.feed(Phase::Moved, -ROW_FULL * 0.5, 0.0, 32, both);
        let ratio = swipe.shown(32).unwrap().ratio;
        assert!((ratio - 0.5).abs() < 1e-3, "{ratio}");
    }

    #[test]
    fn a_vertical_mouse_scroll_after_a_swipe_is_the_lists() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        assert!(swipe.feed(Phase::Ended, 0.0, 0.0, 32, both).fire.is_some());
        assert!(!swipe.feed(Phase::Moved, 0.0, 30.0, 40, both).consumed);
        // Sideways momentum is still the swipe's.
        assert!(swipe.feed(Phase::Moved, 60.0, 0.0, 48, both).consumed);
        // Vertical scrolls do not keep the momentum window open.
        assert!(!swipe.feed(Phase::Moved, 0.0, 30.0, 300, both).consumed);
        assert!(
            !swipe
                .feed(Phase::Moved, 60.0, 0.0, 48 + MOMENTUM_GAP_MS, both)
                .consumed
        );
    }

    #[test]
    fn a_full_left_swipe_replies_and_a_short_one_springs_back() {
        let mut swipe = locked(-1.0);
        let fed = swipe.feed(Phase::Moved, -ROW_FULL, 0.0, 24, both);
        assert!(fed.consumed && fed.haptic);
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 32, both).fire, Some(1));

        let mut swipe = locked(-1.0);
        swipe.feed(Phase::Moved, -ROW_FULL / 2.0, 0.0, 24, both);
        let shown = swipe.shown(24).unwrap();
        assert_eq!((shown.look, shown.target), (Look::Row, 1));
        assert!(shown.shift > 20.0 && shown.shift < THRESHOLD);
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 32, both).fire, None);
        assert!(swipe.animating(40));
        assert!(swipe.shown(40).unwrap().shift < shown.shift);
        assert!(!swipe.animating(32 + SLIDE_MS));
        assert_eq!(swipe.shown(32 + SLIDE_MS), None);
    }

    #[test]
    fn a_right_swipe_goes_back_and_needs_less_travel() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        let shown = swipe.shown(24).unwrap();
        assert_eq!(
            (shown.look, shown.direction),
            (Look::Arrow, Direction::Right)
        );
        assert_eq!(shown.ratio, 1.0);
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 32, both).fire, Some(2));
    }

    #[test]
    fn backing_off_one_threshold_from_any_overshoot_cancels_an_arrow() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL * 6.0, 0.0, 24, both);
        swipe.feed(Phase::Moved, -ARROW_FULL * 0.5, 0.0, 32, both);
        let ratio = swipe.shown(32).unwrap().ratio;
        assert!((ratio - 0.5).abs() < 1e-3, "{ratio}");
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 40, both).fire, None);
    }

    #[test]
    fn a_vertical_scroll_stays_the_lists_to_its_end() {
        let mut swipe = SectionSwipe::default();
        swipe.feed(Phase::Started, -1.0, 4.0, 0, both);
        swipe.feed(Phase::Moved, -2.0, 40.0, 8, both);
        for t in 2..20 {
            assert!(!swipe.feed(Phase::Moved, -90.0, 0.0, t * 8, both).consumed);
        }
        assert_eq!(swipe.feed(Phase::Ended, 0.0, 0.0, 200, both).fire, None);
        assert_eq!(swipe.shown(200), None);
    }

    #[test]
    fn a_direction_with_nothing_to_do_is_the_lists() {
        let mut swipe = SectionSwipe::<u8>::default();
        swipe.feed(Phase::Started, 5.0, 0.0, 0, |_| None);
        assert!(!swipe.feed(Phase::Moved, 500.0, 0.0, 8, both).consumed);
        assert!(!swipe.pulling());
    }

    #[test]
    fn moves_without_a_begin_phase_never_swipe() {
        let mut swipe = SectionSwipe::default();
        for t in 0..10 {
            assert!(!swipe.feed(Phase::Moved, -100.0, 0.0, t * 8, both).consumed);
        }
        assert!(!swipe.pulling());
    }

    #[test]
    fn momentum_after_the_release_is_swallowed_and_runs_nothing() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        assert!(swipe.feed(Phase::Ended, 0.0, 0.0, 32, both).fire.is_some());
        let fed = swipe.feed(Phase::Moved, 60.0, 3.0, 40, both);
        assert!(fed.consumed && fed.fire.is_none());
        // Windows closes the inertia with a second end.
        assert_eq!(
            swipe.feed(Phase::Ended, 0.0, 0.0, 48, both),
            Fed::NOTHING,
            "the action ran once"
        );
        assert!(!swipe.feed(Phase::Moved, 0.0, 9.0, 56, both).consumed);
    }

    #[test]
    fn a_plain_scroll_after_a_pause_is_not_swallowed() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Ended, 0.0, 0.0, 24, both);
        let late = 24 + MOMENTUM_GAP_MS;
        assert!(!swipe.feed(Phase::Moved, 0.0, 30.0, late, both).consumed);
    }

    #[test]
    fn a_cancel_or_a_lost_end_runs_nothing() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        let fed = swipe.feed(Phase::Cancelled, 0.0, 0.0, 32, both);
        assert!(fed.redraw && fed.fire.is_none());
        assert!(!swipe.pulling());

        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        let fed = swipe.feed(Phase::Started, 0.0, 0.0, 900, both);
        assert!(fed.redraw && fed.fire.is_none());
        assert!(!swipe.pulling());
    }

    #[test]
    fn fingers_may_rest_before_they_lift() {
        let mut swipe = locked(1.0);
        swipe.feed(Phase::Moved, ARROW_FULL, 0.0, 24, both);
        assert_eq!(
            swipe.feed(Phase::Ended, 0.0, 0.0, 9_000, both).fire,
            Some(2)
        );
    }

    #[test]
    fn passing_the_threshold_bounces_once_and_re_arms_below_it() {
        let mut swipe = locked(-1.0);
        assert!(swipe.feed(Phase::Moved, -ROW_FULL, 0.0, 100, both).haptic);
        assert!(!swipe.feed(Phase::Moved, -10.0, 0.0, 108, both).haptic);
        let bounce = swipe.shown(100 + REACH_MS / 4).unwrap().bounce;
        assert!((bounce - BOUNCE_PART).abs() < 1e-3);
        assert!(swipe.animating(200));
        assert!(!swipe.animating(100 + REACH_MS / 2));
        assert_eq!(swipe.shown(100 + REACH_MS).unwrap().bounce, 0.0);
        swipe.feed(Phase::Moved, ROW_FULL / 2.0, 0.0, 700, both);
        assert!(swipe.feed(Phase::Moved, -ROW_FULL, 0.0, 708, both).haptic);
    }
}
