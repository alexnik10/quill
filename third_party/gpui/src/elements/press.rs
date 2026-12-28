// Added by the Quill project (2026). See third_party/gpui/QUILL-CHANGES.md.
//! QUILL: a ripple in place of an element's active style
//! (`StatefulInteractiveElement::press_ripple`): a wave that starts where the
//! element is pressed, fills it and fades once it is let go.
//!
//! The wave is a stage of the element's own state. While it moves, the
//! element asks for the next frame each time it is painted; a wave that is
//! done, or that waits under a held button, asks for none. With reduced
//! motion there is no wave and the active style is drawn as ever.

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_scheduler::Instant;

use crate::{
    App, Bounds, ContentMask, Corners, Hsla, Pixels, Point, Window, fill, point, px, size,
};

/// How a [`press_ripple`](crate::StatefulInteractiveElement::press_ripple)
/// looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressRipple {
    /// The wave's fill, drawn over the element's background.
    pub color: Hsla,
    /// How long it takes to reach the element's far corner.
    pub grow: Duration,
    /// How long it takes to fade once the element is let go.
    pub fade: Duration,
}

impl PressRipple {
    /// The time a wave always gets before it starts to fade, so that a quick
    /// click and a key show one too.
    fn least(&self) -> Duration {
        self.grow / 2
    }
}

/// Where a wave is. Its origin is in the element's own coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Wave {
    #[default]
    Still,
    Held {
        from: Point<Pixels>,
        since: Instant,
    },
    Leaving {
        from: Point<Pixels>,
        since: Instant,
        /// When it starts to fade.
        fades: Instant,
    },
}

/// What a wave draws at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WaveFrame {
    from: Point<Pixels>,
    /// How far it has got, 0 to 1.
    grown: f32,
    opacity: f32,
    /// Whether the next frame differs.
    moves: bool,
}

fn part(elapsed: Duration, of: Duration) -> f32 {
    match of.is_zero() {
        true => 1.,
        false => (elapsed.as_secs_f32() / of.as_secs_f32()).clamp(0., 1.),
    }
}

impl Wave {
    /// The frame at `now`; a wave that is over becomes `Still`.
    fn frame(&mut self, ripple: &PressRipple, now: Instant) -> Option<WaveFrame> {
        let (from, since, faded) = match *self {
            Self::Still => return None,
            Self::Held { from, since } => (from, since, 0.),
            Self::Leaving { from, since, fades } => {
                let faded = part(now.saturating_duration_since(fades), ripple.fade);
                (from, since, faded)
            }
        };
        if faded >= 1. {
            *self = Self::Still;
            return None;
        }
        let grown = part(now.saturating_duration_since(since), ripple.grow);
        let left = 1. - grown;
        Some(WaveFrame {
            from,
            grown: 1. - left * left,
            opacity: 1. - faded,
            moves: grown < 1. || matches!(self, Self::Leaving { .. }),
        })
    }

    fn let_go(&mut self, ripple: &PressRipple, now: Instant) {
        if let Self::Held { from, since } = *self {
            *self = Self::Leaving {
                from,
                since,
                fades: now.max(since + ripple.least()),
            };
        }
    }
}

/// The press on one element, which another element may draw too
/// ([`InteractiveElement::track_press`](crate::StatefulInteractiveElement::track_press)):
/// Quill draws some elements a second time above a playing clip.
#[derive(Clone, Debug, Default)]
pub struct PressHandle(Rc<PressState>);

#[derive(Debug, Default)]
struct PressState {
    wave: Cell<Wave>,
    down: Cell<bool>,
}

impl PressHandle {
    /// Whether the element is held down.
    pub fn is_down(&self) -> bool {
        self.0.down.get()
    }

    pub(crate) fn set_down(&self, down: bool) {
        self.0.down.set(down);
    }

    /// A press at `from`, in the element's own coordinates.
    pub(crate) fn press(&self, from: Point<Pixels>, cx: &App) {
        let since = cx.background_executor().now();
        self.0.wave.set(Wave::Held { from, since });
    }

    /// The press is over, by a release or a drag. Returns whether there was
    /// a wave to let go.
    pub(crate) fn let_go(&self, ripple: &PressRipple, cx: &App) -> bool {
        let mut wave = self.0.wave.get();
        let held = matches!(wave, Wave::Held { .. });
        wave.let_go(ripple, cx.background_executor().now());
        self.0.wave.set(wave);
        held
    }

    /// No wave, at once.
    pub(crate) fn clear(&self) {
        self.0.wave.set(Wave::Still);
    }

    /// Draws the wave over `bounds`, inside `corners`. Returns whether it
    /// still moves.
    pub fn paint_wave(
        &self,
        ripple: &PressRipple,
        bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        window: &mut Window,
        cx: &App,
    ) -> bool {
        let mut wave = self.0.wave.get();
        let frame = wave.frame(ripple, cx.background_executor().now());
        self.0.wave.set(wave);
        let Some(frame) = frame else {
            return false;
        };
        let far = |at: Pixels, length: Pixels| f32::from(at.max(length - at));
        let (x, y) = (
            far(frame.from.x, bounds.size.width),
            far(frame.from.y, bounds.size.height),
        );
        let radius = px((x * x + y * y).sqrt() * frame.grown);
        if radius > px(0.) {
            let center = bounds.origin + frame.from;
            let circle = Bounds::new(
                center - point(radius, radius),
                size(radius * 2., radius * 2.),
            );
            let color = ripple.color.opacity(frame.opacity);
            window.with_content_mask(Some(ContentMask::rounded(bounds, corners)), |window| {
                window.paint_quad(fill(circle, color).corner_radii(radius));
            });
        }
        frame.moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIPPLE: PressRipple = PressRipple {
        color: Hsla {
            h: 0.,
            s: 0.,
            l: 0.,
            a: 0.1,
        },
        grow: Duration::from_millis(200),
        fade: Duration::from_millis(100),
    };

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_held_wave_grows_and_then_waits() {
        let start = Instant::now();
        let from = point(px(3.), px(4.));
        let mut wave = Wave::Held { from, since: start };
        let half = wave.frame(&RIPPLE, after(start, 100)).expect("a wave");
        assert!(half.moves && half.grown > 0.5 && half.grown < 1.);
        let full = wave.frame(&RIPPLE, after(start, 5000)).expect("a wave");
        assert_eq!((full.grown, full.opacity, full.moves), (1., 1., false));
    }

    #[test]
    fn a_wave_let_go_fades_and_is_over() {
        let start = Instant::now();
        let from = point(px(0.), px(0.));
        let mut wave = Wave::Held { from, since: start };
        // A quick click still shows half of the way.
        wave.let_go(&RIPPLE, after(start, 10));
        let early = wave.frame(&RIPPLE, after(start, 90)).expect("a wave");
        assert_eq!(early.opacity, 1.);
        let late = wave.frame(&RIPPLE, after(start, 150)).expect("a wave");
        assert!(late.opacity < 1. && late.moves);
        assert_eq!(wave.frame(&RIPPLE, after(start, 200)), None);
        assert_eq!(wave, Wave::Still);
    }

    #[test]
    fn letting_go_twice_changes_nothing() {
        let start = Instant::now();
        let from = point(px(0.), px(0.));
        let mut wave = Wave::Held { from, since: start };
        wave.let_go(&RIPPLE, after(start, 300));
        let left = wave;
        wave.let_go(&RIPPLE, after(start, 350));
        assert_eq!(wave, left);
        let mut still = Wave::Still;
        still.let_go(&RIPPLE, start);
        assert_eq!(still, Wave::Still);
    }
}
