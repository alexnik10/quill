//! The small copies a custom emoji reaction throws out when it is added
//! (Telegram Desktop `ReactionFlyAnimation::generateMiniCopies` and
//! `paintMiniCopies`). Which way each goes comes from a seed, so a redraw
//! finds it where it was.
#![deny(clippy::indexing_slicing)]

use std::time::Duration;

/// `kMiniCopies`.
pub const COPIES: usize = 7;
/// `kMiniCopiesDurationMax`: when the last one is gone.
pub const COPIES_FOR: Duration = Duration::from_millis(1400);
/// `kMiniCopiesDurationMin`.
const SHORTEST_MS: u64 = 700;
/// `kMiniCopiesScaleInDuration`, and the same out, of [`COPIES_FOR`].
const SCALE_STEP: f32 = 200. / 1400.;
/// The size tdesktop spreads them by: the chip's 32px and half of it again.
const SPREAD: i64 = 48;
/// A custom emoji's side under a message, in px.
const EMOJI: f32 = 20.;

/// The side of the square around the chip's middle that no copy leaves:
/// the spread, and half the largest copy, each way.
pub const AREA: f32 = 2. * (SPREAD as f32 + 10.);

/// The height of the path at `t` in `0..=1` (`Ui::ComputeFlyParabola`):
/// from `from` to `to`, peaking `up` above the higher end.
pub fn parabola(from: f32, to: f32, up: f32, t: f32) -> f32 {
    let rise = to - from;
    let (a, b) = if rise == 0. {
        (4. * up, -4. * up)
    } else {
        let ratio = (rise.min(0.) - up) / rise;
        let root = (ratio * (ratio - 1.)).sqrt();
        let peak = if rise > 0. {
            ratio + root
        } else {
            ratio - root
        };
        let a = rise / (1. - 2. * peak);
        (a, rise - a)
    };
    a * t * t + b * t + from
}

/// One copy's way out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MiniCopy {
    max_scale: f32,
    /// Its share of [`COPIES_FOR`].
    lasts: f32,
    fly_up: f32,
    end_x: f32,
    end_y: f32,
}

impl MiniCopy {
    /// Offset from the chip's middle and size against the emoji's, at
    /// `progress` of [`COPIES_FOR`]; `None` once it is gone.
    pub fn at(&self, progress: f32) -> Option<(f32, f32, f32)> {
        if !(0. ..self.lasts).contains(&progress) {
            return None;
        }
        let along = progress / self.lasts;
        let grown = (progress / SCALE_STEP).min(1.);
        let left = ((self.lasts - progress) / SCALE_STEP).min(1.);
        Some((
            self.end_x * along,
            parabola(0., self.end_y, self.fly_up, along),
            self.max_scale * grown.min(left),
        ))
    }
}

/// splitmix64: the next of a fixed sequence.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

pub fn mini_copies(seed: u64) -> [MiniCopy; COPIES] {
    let mut state = seed;
    let mut between = move |low: i64, high: i64| {
        let span = high.saturating_sub(low).max(0).unsigned_abs() + 1;
        low + i64::try_from(next(&mut state) % span).unwrap_or(0)
    };
    std::array::from_fn(|_| {
        let max_scale = 0.6 + 0.3 * between(0, 1000) as f32 / 1000.;
        let lasts = between(SHORTEST_MS as i64, COPIES_FOR.as_millis() as i64);
        let half = ((max_scale * EMOJI).ceil() as i64 + 1) / 2;
        MiniCopy {
            max_scale,
            lasts: lasts as f32 / COPIES_FOR.as_millis() as f32,
            fly_up: between(SPREAD / 4, (SPREAD - half).max(SPREAD / 4 + 1)) as f32,
            end_x: between(-SPREAD, SPREAD) as f32,
            end_y: between(SPREAD - SPREAD / 4, SPREAD) as f32,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_grows_flies_out_and_is_gone() {
        let copies = mini_copies(7);
        assert_eq!(copies, mini_copies(7), "the same on every redraw");
        assert_ne!(copies, mini_copies(8));
        for copy in copies {
            assert_eq!(copy.at(0.), Some((0., 0., 0.)));
            let (_, up, scale) = copy.at(copy.lasts * 0.3).expect("flying");
            assert!(up < 0., "it rises first");
            assert!(scale > 0.3 && scale <= 0.9);
            let (x, y, scale) = copy.at(copy.lasts - 0.001).expect("still there");
            assert!((x - copy.end_x).abs() < 1. && (y - copy.end_y).abs() < 2.);
            assert!(scale < 0.02, "shrunk away");
            assert_eq!(copy.at(copy.lasts), None);
            assert!(copy.lasts >= 0.5 && copy.lasts <= 1.);
        }
    }

    #[test]
    fn no_copy_leaves_its_area() {
        for seed in 0..500 {
            for copy in mini_copies(seed) {
                for step in 0..=100 {
                    let Some((x, y, scale)) = copy.at(step as f32 / 100.) else {
                        continue;
                    };
                    let half = EMOJI * scale / 2.;
                    assert!(x.abs() + half <= AREA / 2., "{seed} {x}");
                    assert!(y.abs() + half <= AREA / 2., "{seed} {y}");
                }
            }
        }
    }

    #[test]
    fn the_path_ends_where_it_aims_and_peaks_above() {
        for (from, to) in [(0., 100.), (100., 0.), (40., 40.)] {
            assert_eq!(parabola(from, to, 50., 0.), from);
            assert!((parabola(from, to, 50., 1.) - to).abs() < 0.01);
            let top = (0..=1000)
                .map(|i| parabola(from, to, 50., i as f32 / 1000.))
                .fold(f32::MAX, f32::min);
            assert!(
                (top - (from.min(to) - 50.)).abs() < 0.5,
                "{from} {to} {top}"
            );
        }
    }
}
