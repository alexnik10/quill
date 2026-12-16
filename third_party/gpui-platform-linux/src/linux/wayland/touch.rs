// QUILL: wl_touch contact bookkeeping. It holds no Wayland objects and reads
// no clock, so `client.rs` feeds it the protocol's events and the current
// `Instant`, then hands the touch events it returns to their windows.

use std::time::{Duration, Instant};

use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase};
use gpui_util::collections::FxHashMap;

// A wl_touch time jump this large (clock wrap, another clock) is not
// delivery latency: `touch_instant` starts a new base.
const TOUCH_CLOCK_RESYNC: Duration = Duration::from_secs(60);

// Maps wl_touch event times (milliseconds on the compositor's clock) onto
// `Instant`, see `touch_instant`.
#[derive(Default)]
pub(super) struct TouchClock {
    // `Instant` of the compositor clock's zero.
    base: Option<Instant>,
    // The latest time seen since the base last moved: a time before it
    // (the clock went back, or its `u32` wrapped) has no `Instant`.
    latest: Option<u32>,
}

// Maps a wl_touch event time to an `Instant`, so gpui measures fling
// velocity on when the compositor saw the touch, not on when the busy main
// thread got to it. The base is `now - time` at a touch down, lowered by
// later touch downs that arrive sooner (delivery is never early, so the
// lowest is the best estimate of the clock's zero). It moves only at a
// touch down with no other touch active (`resync`), so the times of one
// gesture stay evenly spaced. A time is never later than `now`: an event
// delivered faster than the one that set the base must not land in the
// future of the long-press timer or momentum ticks. `None` when the time
// cannot be mapped: gpui then uses when it handles the event.
pub(super) fn touch_instant(
    clock: &mut TouchClock,
    time: u32,
    resync: bool,
    now: Instant,
) -> Option<Instant> {
    let since_zero = Duration::from_millis(u64::from(time));
    if resync {
        clock.latest = None;
        match now.checked_sub(since_zero) {
            Some(candidate) => {
                let keep = clock.base.is_some_and(|base| {
                    candidate >= base && candidate.duration_since(base) < TOUCH_CLOCK_RESYNC
                });
                if !keep {
                    clock.base = Some(candidate);
                }
            }
            None => clock.base = None,
        }
    } else if clock.latest.is_some_and(|latest| time < latest) {
        return None;
    }
    clock.latest = Some(clock.latest.map_or(time, |latest| latest.max(time)));
    let at = clock.base?.checked_add(since_zero)?;
    Some(at.min(now))
}

// One touchscreen contact in progress.
struct ActiveTouch<W> {
    window: W,
    id: TouchId,
    position: Point<Pixels>,
    // Time of a motion not yet sent to the window: motions are sent once
    // per wl_touch frame.
    unsent_motion: Option<u32>,
}

// The contacts of one wl_touch, keyed by the compositor's touch id (which
// it may reuse), each with the window it started on and a gpui id that is
// never reused. `W` is the window the events go to.
pub(super) struct TouchTracker<W> {
    touches: FxHashMap<i32, ActiveTouch<W>>,
    next_id: u64,
    clock: TouchClock,
}

impl<W> Default for TouchTracker<W> {
    fn default() -> Self {
        Self {
            touches: FxHashMap::default(),
            next_id: 1,
            clock: TouchClock::default(),
        }
    }
}

pub(super) type TouchInputs<W> = Vec<(W, TouchEvent)>;

fn touch_event(
    id: TouchId,
    phase: TouchPhase,
    position: Point<Pixels>,
    timestamp: Option<Instant>,
) -> TouchEvent {
    TouchEvent {
        id,
        phase,
        position,
        predicted_position: None,
        force: None,
        timestamp,
    }
}

impl<W: Clone> TouchTracker<W> {
    // `wl_touch::Event::Down`. `window` is `None` when the surface is not
    // one of ours: a contact still holding the id is cancelled either way,
    // as the compositor reuses ids only for ended contacts.
    pub(super) fn down(
        &mut self,
        wl_id: i32,
        window: Option<W>,
        position: Point<Pixels>,
        time: u32,
        now: Instant,
    ) -> TouchInputs<W> {
        let mut inputs = Vec::new();
        if let Some(stale) = self.touches.remove(&wl_id) {
            inputs.push(cancelled(stale));
        }
        let Some(window) = window else {
            return inputs;
        };
        let resync = self.touches.is_empty();
        let timestamp = touch_instant(&mut self.clock, time, resync, now);
        let id = TouchId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        self.touches.insert(
            wl_id,
            ActiveTouch {
                window: window.clone(),
                id,
                position,
                unsent_motion: None,
            },
        );
        inputs.push((
            window,
            touch_event(id, TouchPhase::Started, position, timestamp),
        ));
        inputs
    }

    // `wl_touch::Event::Motion`: only recorded, the motions of one frame
    // (every finger, and any backlog the compositor merged) go out together
    // at its end.
    pub(super) fn motion(&mut self, wl_id: i32, position: Point<Pixels>, time: u32) {
        if let Some(touch) = self.touches.get_mut(&wl_id) {
            touch.position = position;
            touch.unsent_motion = Some(time);
        }
    }

    // `wl_touch::Event::Frame`: one `Moved` per contact that moved, oldest
    // first.
    pub(super) fn frame(&mut self, now: Instant) -> TouchInputs<W> {
        let mut moved: Vec<_> = self
            .touches
            .values_mut()
            .filter_map(|touch| {
                let time = touch.unsent_motion.take()?;
                Some((time, touch.id, touch.position, touch.window.clone()))
            })
            .collect();
        moved.sort_by_key(|(time, id, _, _)| (*time, *id));
        moved
            .into_iter()
            .map(|(time, id, position, window)| {
                let timestamp = touch_instant(&mut self.clock, time, false, now);
                (
                    window,
                    touch_event(id, TouchPhase::Moved, position, timestamp),
                )
            })
            .collect()
    }

    // `wl_touch::Event::Up`: a motion in the same frame as the release
    // still counts, so it is sent before `Ended`.
    pub(super) fn up(&mut self, wl_id: i32, time: u32, now: Instant) -> TouchInputs<W> {
        let Some(touch) = self.touches.remove(&wl_id) else {
            return Vec::new();
        };
        let mut inputs = Vec::with_capacity(2);
        if let Some(motion_time) = touch.unsent_motion {
            let timestamp = touch_instant(&mut self.clock, motion_time, false, now);
            inputs.push((
                touch.window.clone(),
                touch_event(touch.id, TouchPhase::Moved, touch.position, timestamp),
            ));
        }
        let timestamp = touch_instant(&mut self.clock, time, false, now);
        inputs.push((
            touch.window,
            touch_event(touch.id, TouchPhase::Ended, touch.position, timestamp),
        ));
        inputs
    }

    // `wl_touch::Event::Cancel`, or the seat losing its touch capability:
    // every contact ends as cancelled, so no gesture is left waiting.
    pub(super) fn cancel_all(&mut self) -> TouchInputs<W> {
        let mut stale: Vec<_> = self.touches.drain().map(|(_, touch)| touch).collect();
        stale.sort_by_key(|touch| touch.id);
        stale.into_iter().map(cancelled).collect()
    }
}

fn cancelled<W>(touch: ActiveTouch<W>) -> (W, TouchEvent) {
    (
        touch.window,
        touch_event(touch.id, TouchPhase::Cancelled, touch.position, None),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    fn at(x: f32) -> Point<Pixels> {
        point(px(x), px(0.))
    }

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    // A fixed origin: every `now` is built from it, so no test reads the clock
    // twice.
    fn origin() -> Instant {
        Instant::now() + Duration::from_secs(1_000_000)
    }

    type Seen = (
        &'static str,
        TouchId,
        TouchPhase,
        Point<Pixels>,
        Option<Instant>,
    );

    fn seen(inputs: TouchInputs<&'static str>) -> Vec<Seen> {
        inputs
            .into_iter()
            .map(|(window, event)| {
                (
                    window,
                    event.id,
                    event.phase,
                    event.position,
                    event.timestamp,
                )
            })
            .collect()
    }

    #[test]
    fn first_resync_sets_the_base() {
        let now = origin();
        let mut clock = TouchClock::default();
        assert_eq!(touch_instant(&mut clock, 5_000, true, now), Some(now));
        assert_eq!(clock.base, Some(now - ms(5_000)));
        assert_eq!(
            touch_instant(&mut clock, 5_016, false, now + ms(40)),
            Some(now + ms(16))
        );
    }

    #[test]
    fn a_lower_base_replaces_the_previous_one() {
        let start = origin();
        let mut clock = TouchClock::default();
        // Delivered 30ms late: base is 30ms too high.
        touch_instant(&mut clock, 1_000, true, start + ms(30));
        // Delivered on time: base drops to the true zero.
        let now = start + ms(1_000);
        assert_eq!(touch_instant(&mut clock, 2_000, true, now), Some(now));
        assert_eq!(clock.base, Some(start - ms(1_000)));
        // A later, slower delivery does not raise it again.
        let late = start + ms(2_050);
        assert_eq!(
            touch_instant(&mut clock, 3_000, true, late),
            Some(start + ms(2_000))
        );
        assert_eq!(clock.base, Some(start - ms(1_000)));
    }

    #[test]
    fn a_jump_over_a_minute_resyncs_the_base() {
        let start = origin();
        let mut clock = TouchClock::default();
        touch_instant(&mut clock, 1_000, true, start);
        let now = start + ms(1_000);
        assert_eq!(touch_instant(&mut clock, 2_000, true, now), Some(now));
        // The compositor's clock restarted: 62s later its time is back at
        // 1000, a base a minute above the old one.
        let later = start + Duration::from_secs(62);
        assert_eq!(touch_instant(&mut clock, 1_000, true, later), Some(later));
        assert_eq!(clock.base, Some(later - ms(1_000)));
    }

    // The earliest `Instant` there is: nothing can be subtracted from it.
    fn earliest() -> Instant {
        let mut earliest = origin();
        let mut step = Duration::MAX;
        while !step.is_zero() {
            match earliest.checked_sub(step) {
                Some(earlier) => earliest = earlier,
                None => step /= 2,
            }
        }
        earliest
    }

    #[test]
    fn a_time_before_the_earliest_instant_has_no_instant() {
        let mut clock = TouchClock::default();
        let now = origin();
        touch_instant(&mut clock, 1_000, true, now);
        // `now - time` does not exist: the old base is dropped too, as it
        // belongs to a clock this time is not on.
        let now = earliest() + ms(500);
        assert_eq!(touch_instant(&mut clock, 1_000, true, now), None);
        assert_eq!(clock.base, None);
        assert_eq!(touch_instant(&mut clock, 1_016, false, now), None);
    }

    #[test]
    fn a_time_is_never_after_now() {
        let start = origin();
        let mut clock = TouchClock::default();
        // The touch down arrived 40ms late, the motion on time: unclamped it
        // would be 40ms in the future.
        touch_instant(&mut clock, 1_000, true, start + ms(40));
        let now = start + ms(16);
        assert_eq!(touch_instant(&mut clock, 1_016, false, now), Some(now));
    }

    #[test]
    fn a_time_going_back_within_a_gesture_has_no_instant() {
        let start = origin();
        let mut clock = TouchClock::default();
        touch_instant(&mut clock, 1_000, true, start);
        assert!(touch_instant(&mut clock, 1_032, false, start + ms(32)).is_some());
        assert_eq!(
            touch_instant(&mut clock, 1_016, false, start + ms(40)),
            None
        );
        // Later times still map.
        assert_eq!(
            touch_instant(&mut clock, 1_048, false, start + ms(60)),
            Some(start + ms(48))
        );
    }

    #[test]
    fn a_wrapped_clock_within_a_gesture_has_no_instant() {
        let start = origin();
        let mut clock = TouchClock::default();
        let before_wrap = u32::MAX - 10;
        touch_instant(&mut clock, before_wrap, true, start);
        // 20ms later the u32 wrapped: unchecked it maps ~49.7 days back.
        assert_eq!(touch_instant(&mut clock, 9, false, start + ms(20)), None);
        // The next gesture resyncs onto the wrapped clock.
        let next = start + ms(100);
        assert_eq!(touch_instant(&mut clock, 89, true, next), Some(next));
    }

    #[test]
    fn down_frame_up_send_started_moved_ended() {
        let now = origin();
        let mut touches = TouchTracker::default();
        assert_eq!(
            seen(touches.down(7, Some("w"), at(1.), 1_000, now)),
            [("w", TouchId(1), TouchPhase::Started, at(1.), Some(now))]
        );
        touches.motion(7, at(2.), 1_008);
        touches.motion(7, at(3.), 1_016);
        assert_eq!(touches.frame(now + ms(5)).len(), 1);
        assert!(touches.frame(now + ms(6)).is_empty());
        assert_eq!(
            seen(touches.up(7, 1_032, now + ms(40))),
            [(
                "w",
                TouchId(1),
                TouchPhase::Ended,
                at(3.),
                Some(now + ms(32))
            )]
        );
        assert!(touches.up(7, 1_040, now + ms(50)).is_empty());
    }

    #[test]
    fn motions_are_coalesced_per_frame() {
        let now = origin();
        let mut touches = TouchTracker::default();
        touches.down(1, Some("w"), at(0.), 1_000, now);
        touches.down(2, Some("w"), at(50.), 1_002, now + ms(2));
        touches.motion(2, at(51.), 1_010);
        touches.motion(1, at(1.), 1_008);
        touches.motion(1, at(2.), 1_012);
        assert_eq!(
            seen(touches.frame(now + ms(30))),
            [
                (
                    "w",
                    TouchId(2),
                    TouchPhase::Moved,
                    at(51.),
                    Some(now + ms(10))
                ),
                (
                    "w",
                    TouchId(1),
                    TouchPhase::Moved,
                    at(2.),
                    Some(now + ms(12))
                ),
            ]
        );
    }

    #[test]
    fn up_sends_its_frames_unsent_motion_before_ended() {
        let now = origin();
        let mut touches = TouchTracker::default();
        touches.down(3, Some("w"), at(0.), 1_000, now);
        touches.motion(3, at(9.), 1_010);
        assert_eq!(
            seen(touches.up(3, 1_012, now + ms(20))),
            [
                (
                    "w",
                    TouchId(1),
                    TouchPhase::Moved,
                    at(9.),
                    Some(now + ms(10))
                ),
                (
                    "w",
                    TouchId(1),
                    TouchPhase::Ended,
                    at(9.),
                    Some(now + ms(12))
                ),
            ]
        );
        assert!(touches.frame(now + ms(21)).is_empty());
    }

    #[test]
    fn a_reused_id_cancels_the_previous_contact() {
        let now = origin();
        let mut touches = TouchTracker::default();
        touches.down(4, Some("a"), at(1.), 1_000, now);
        assert_eq!(
            seen(touches.down(4, Some("b"), at(2.), 1_100, now + ms(100))),
            [
                ("a", TouchId(1), TouchPhase::Cancelled, at(1.), None),
                (
                    "b",
                    TouchId(2),
                    TouchPhase::Started,
                    at(2.),
                    Some(now + ms(100))
                ),
            ]
        );
    }

    #[test]
    fn a_reused_id_on_an_unknown_surface_still_cancels() {
        let now = origin();
        let mut touches = TouchTracker::default();
        touches.down(4, Some("a"), at(1.), 1_000, now);
        assert_eq!(
            seen(touches.down(4, None, at(2.), 1_100, now + ms(100))),
            [("a", TouchId(1), TouchPhase::Cancelled, at(1.), None)]
        );
        assert!(touches.up(4, 1_200, now + ms(200)).is_empty());
        assert!(touches.cancel_all().is_empty());
    }

    #[test]
    fn cancel_or_losing_the_touch_capability_drains_every_contact() {
        let now = origin();
        let mut touches = TouchTracker::default();
        touches.down(1, Some("a"), at(1.), 1_000, now);
        touches.down(2, Some("b"), at(2.), 1_001, now);
        touches.motion(2, at(3.), 1_010);
        assert_eq!(
            seen(touches.cancel_all()),
            [
                ("a", TouchId(1), TouchPhase::Cancelled, at(1.), None),
                ("b", TouchId(2), TouchPhase::Cancelled, at(3.), None),
            ]
        );
        assert!(touches.frame(now + ms(20)).is_empty());
        assert!(touches.up(1, 1_020, now + ms(20)).is_empty());
        assert!(touches.cancel_all().is_empty());
    }

    #[test]
    fn gpui_ids_are_never_reused() {
        let now = origin();
        let mut touches = TouchTracker::default();
        for (n, time) in [(1, 1_000), (2, 1_100), (3, 1_200)] {
            let started = seen(touches.down(0, Some("w"), at(0.), time, now));
            assert_eq!(started.last().map(|event| event.1), Some(TouchId(n)));
            touches.up(0, time + 10, now);
        }
    }
}
