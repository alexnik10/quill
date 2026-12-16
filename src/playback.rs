//! Audio/voice-note playback clock (Phase 4.6).
//!
//! Pure seek-state machine behind the history-row seek bars: it tracks the
//! elapsed position of one track against the TDLib `duration`, with
//! pause/resume and clamped seeking. There is no GPUI and no subprocess
//! here — the UI layer (`src/ui/audio`) owns the in-process player, the
//! `SliderState` entity, and the tick that re-renders while playing.
#![deny(clippy::indexing_slicing)]

use crate::clock::Instant;

/// Playback position for one audio/voice track.
///
/// The clock is one [`Clock`] value: paused at a frozen offset (the pause
/// point or seek target), or running from an offset since an instant.
/// Elapsed time while running is `from + (now - since) * rate`,
/// always clamped to `[0, duration]`. `rate` is the playback speed
/// multiplier (TGX `PlaybackSpeed*`: 0.5x–2x); the player applies the same
/// factor through its `atempo` filter so audio stays in sync.
#[derive(Debug, Clone)]
pub struct PlaybackClock {
    duration_secs: f64,
    clock: Clock,
    rate: f64,
}

/// Where the playhead is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Clock {
    /// Frozen at `at` seconds.
    Paused { at: f64 },
    /// Advancing from `from` seconds since `since`.
    Playing { from: f64, since: Instant },
}

/// Bounds for [`PlaybackClock::set_rate`] (TGX offers 0.5x–2x).
pub const PLAYBACK_RATE_MIN: f64 = 0.5;
pub const PLAYBACK_RATE_MAX: f64 = 2.0;

impl PlaybackClock {
    /// New clock for a track of `duration_secs` (negative clamped to 0),
    /// paused at position 0, playing at 1x.
    pub fn new(duration_secs: f64) -> Self {
        Self {
            duration_secs: duration_secs.max(0.0),
            clock: Clock::Paused { at: 0.0 },
            rate: 1.0,
        }
    }

    /// Total track length in seconds.
    pub fn duration_secs(&self) -> f64 {
        self.duration_secs
    }

    /// Current playback speed multiplier (1.0 = normal).
    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// Set the playback speed, clamped to `[0.5, 2.0]`. The current
    /// elapsed position is frozen as the new base first, so changing
    /// speed never jumps the playhead (works while playing or paused).
    pub fn set_rate(&mut self, rate: f64) {
        self.set_rate_at(rate, Instant::now());
    }

    /// [`Self::set_rate`] with the time given: for a clock kept on another
    /// time source than the wall clock (the `_at` methods all take one).
    pub fn set_rate_at(&mut self, rate: f64, now: Instant) {
        let at = self.elapsed_secs_at(now);
        self.rate = rate.clamp(PLAYBACK_RATE_MIN, PLAYBACK_RATE_MAX);
        self.clock = match self.clock {
            Clock::Paused { .. } => Clock::Paused { at },
            Clock::Playing { .. } => Clock::Playing {
                from: at,
                since: now,
            },
        };
    }

    /// True while the player is running (elapsed advances).
    pub fn is_playing(&self) -> bool {
        matches!(self.clock, Clock::Playing { .. })
    }

    /// Seconds elapsed, clamped to `[0, duration]`.
    pub fn elapsed_secs(&self) -> f64 {
        self.elapsed_secs_at(Instant::now())
    }

    pub fn elapsed_secs_at(&self, now: Instant) -> f64 {
        let elapsed = match self.clock {
            Clock::Paused { at } => at,
            Clock::Playing { from, since } => {
                from + now.saturating_duration_since(since).as_secs_f64() * self.rate
            }
        };
        elapsed.clamp(0.0, self.duration_secs)
    }

    /// How long until the track ends at `now`; `None` while paused.
    pub fn ends_in_at(&self, now: Instant) -> Option<std::time::Duration> {
        if !self.is_playing() {
            return None;
        }
        let left = (self.duration_secs - self.elapsed_secs_at(now)).max(0.0) / self.rate;
        Some(std::time::Duration::from_secs_f64(left))
    }

    /// Fraction of the track played, in `[0, 1]` (0 when duration is 0).
    pub fn fraction(&self) -> f64 {
        if self.duration_secs <= 0.0 {
            return 0.0;
        }
        (self.elapsed_secs() / self.duration_secs).clamp(0.0, 1.0)
    }

    /// Freeze the clock at the current elapsed position.
    pub fn pause(&mut self) {
        self.pause_at(Instant::now());
    }

    pub fn pause_at(&mut self, now: Instant) {
        self.clock = Clock::Paused {
            at: self.elapsed_secs_at(now),
        };
    }

    /// Continue advancing from the frozen position.
    pub fn resume(&mut self) {
        self.resume_at(Instant::now());
    }

    pub fn resume_at(&mut self, now: Instant) {
        if let Clock::Paused { at } = self.clock {
            self.clock = Clock::Playing {
                from: at,
                since: now,
            };
        }
    }

    /// Move the playhead, clamped to `[0, duration]`. Keeps the
    /// playing/paused state: seeking while playing resumes from the new
    /// position, seeking while paused just moves the frozen offset.
    pub fn seek(&mut self, secs: f64) {
        self.seek_at(secs, Instant::now());
    }

    pub fn seek_at(&mut self, secs: f64, now: Instant) {
        let at = secs.clamp(0.0, self.duration_secs);
        self.clock = match self.clock {
            Clock::Paused { .. } => Clock::Paused { at },
            Clock::Playing { .. } => Clock::Playing {
                from: at,
                since: now,
            },
        };
    }

    /// True when a running clock has reached the end of the track.
    pub fn finished(&self) -> bool {
        self.finished_at(Instant::now())
    }

    pub fn finished_at(&self, now: Instant) -> bool {
        self.is_playing() && self.elapsed_secs_at(now) >= self.duration_secs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_clock_starts_paused_at_zero() {
        let clock = PlaybackClock::new(120.0);
        assert!(!clock.is_playing());
        assert_eq!(clock.elapsed_secs(), 0.0);
        assert_eq!(clock.fraction(), 0.0);
        assert!(!clock.finished());
    }

    #[test]
    fn negative_duration_is_clamped_to_zero() {
        let clock = PlaybackClock::new(-5.0);
        assert_eq!(clock.duration_secs(), 0.0);
        assert_eq!(clock.fraction(), 0.0);
    }

    #[test]
    fn seek_clamps_to_zero_and_duration() {
        let mut clock = PlaybackClock::new(60.0);
        clock.seek(-10.0);
        assert_eq!(clock.elapsed_secs(), 0.0);
        clock.seek(10_000.0);
        assert_eq!(clock.elapsed_secs(), 60.0);
        assert_eq!(clock.fraction(), 1.0);
    }

    #[test]
    fn seek_while_playing_keeps_playing_from_new_position() {
        let mut clock = PlaybackClock::new(60.0);
        clock.resume();
        clock.seek(30.0);
        assert!(clock.is_playing());
        assert!((clock.elapsed_secs() - 30.0).abs() < 0.5);
    }

    #[test]
    fn seek_while_paused_moves_frozen_offset() {
        let mut clock = PlaybackClock::new(60.0);
        clock.seek(20.0);
        assert!(!clock.is_playing());
        assert_eq!(clock.elapsed_secs(), 20.0);
        clock.pause();
        assert_eq!(clock.elapsed_secs(), 20.0);
    }

    #[test]
    fn finished_only_when_playing_past_the_end() {
        let mut clock = PlaybackClock::new(60.0);
        clock.seek(60.0);
        assert!(!clock.finished(), "paused at the end is not finished");
        clock.resume();
        assert!(clock.finished());
        clock.pause();
        assert!(!clock.finished());
    }

    #[test]
    fn pause_resume_are_idempotent() {
        let mut clock = PlaybackClock::new(60.0);
        clock.pause();
        clock.pause();
        assert!(!clock.is_playing());
        clock.resume();
        clock.resume();
        assert!(clock.is_playing());
    }

    #[test]
    fn rate_defaults_to_one_and_clamps() {
        let mut clock = PlaybackClock::new(60.0);
        assert_eq!(clock.rate(), 1.0);
        clock.set_rate(1.5);
        assert_eq!(clock.rate(), 1.5);
        clock.set_rate(99.0);
        assert_eq!(clock.rate(), PLAYBACK_RATE_MAX);
        clock.set_rate(0.0);
        assert_eq!(clock.rate(), PLAYBACK_RATE_MIN);
    }

    #[test]
    fn set_rate_keeps_playhead_position() {
        let mut clock = PlaybackClock::new(60.0);
        clock.seek(20.0);
        clock.set_rate(2.0);
        // Paused: frozen offset unchanged, speed recorded.
        assert_eq!(clock.elapsed_secs(), 20.0);
        assert_eq!(clock.rate(), 2.0);
        clock.resume();
        clock.set_rate(0.5);
        // Playing: no jump at the moment of the change.
        assert!((clock.elapsed_secs() - 20.0).abs() < 0.5);
        assert_eq!(clock.rate(), 0.5);
    }

    #[test]
    fn a_clock_on_its_own_time_moves_with_that_time_only() {
        let start = Instant::now();
        let at = |secs| start + std::time::Duration::from_secs(secs);
        let mut clock = PlaybackClock::new(20.0);
        clock.seek_at(10.0, at(0));
        clock.resume_at(at(0));
        clock.set_rate_at(2.0, at(1));
        assert_eq!(clock.elapsed_secs_at(at(1)), 11.0);
        assert_eq!(clock.elapsed_secs_at(at(3)), 15.0);
        clock.pause_at(at(3));
        assert_eq!(clock.elapsed_secs_at(at(60)), 15.0);
        clock.resume_at(at(60));
        assert!(!clock.finished_at(at(62)));
        assert!(clock.finished_at(at(63)));
    }
}
