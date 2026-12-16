//! Left folder-rail sliding indicator drawn on the sidebar's `AnimationLayer`.
//!
//! Keeps the cached `Sidebar` slice free of per-frame rebuilds when switching
//! folders in the vertical left rail: the active rail item records its
//! prepainted bounds via a measurement `canvas`, and [`RailIndicatorTrack`]
//! glides the left accent pill in `Sidebar`'s live `AnimationLayer`, dropping
//! back to `0` fps as soon as it settles.
#![deny(clippy::indexing_slicing)]

use super::motion::{MotionCurve, RAIL_INDICATOR_DURATION, ScalarMotion, ui_motion_enabled};
use gpui_kit::*;
use quill::clock::Instant;
use std::cell::Cell;
use std::rc::Rc;

const BAR_WIDTH_PX: f32 = 4.0;
const BAR_INSET_Y_PX: f32 = 8.0;
const BAR_RADIUS_PX: f32 = 2.0;
const JITTER_EPSILON_PX: f32 = 0.5;

#[derive(Clone, Copy)]
struct MeasuredRailItem {
    index: usize,
    origin_y: f32,
    height: f32,
    animate: bool,
    at: Instant,
}

#[derive(Clone, Copy, Default)]
struct RailIndicatorState {
    selected: Option<usize>,
    top: ScalarMotion,
    height: ScalarMotion,
    measured: Option<MeasuredRailItem>,
    drawn: Option<Bounds<Pixels>>,
}

/// Coordinates the left folder rail's accent indicator across `Sidebar`
/// prepaints and `AnimationLayer` paints without `RefCell` borrows.
#[derive(Clone, Default)]
pub(super) struct RailIndicatorTrack {
    state: Rc<Cell<RailIndicatorState>>,
}

impl RailIndicatorTrack {
    /// Record the selected rail item's prepainted window bounds.
    pub(super) fn record_selected(
        &self,
        index: usize,
        item_bounds: Bounds<Pixels>,
        animate: bool,
        at: Instant,
    ) {
        let height = f32::from(item_bounds.size.height);
        if height <= 0.0 {
            return;
        }
        let mut state = self.state.get();
        state.measured = Some(MeasuredRailItem {
            index,
            origin_y: f32::from(item_bounds.origin.y),
            height,
            animate,
            at,
        });
        self.state.set(state);
    }

    /// Clear tracked motion when the Left folder rail is inactive or unlayered.
    pub(super) fn reset(&self) {
        self.state.set(RailIndicatorState::default());
    }

    #[cfg(test)]
    pub(super) fn drawn_bounds(&self) -> Option<Bounds<Pixels>> {
        self.state.get().drawn
    }

    pub(super) fn is_moving(&self) -> bool {
        let state = self.state.get();
        state.top.is_moving() || state.height.is_moving()
    }

    fn reconcile(&self, viewport_bounds: Bounds<Pixels>) {
        let mut state = self.state.get();
        let Some(m) = state.measured.take() else {
            return;
        };
        let rel_top = m.origin_y - f32::from(viewport_bounds.origin.y) + BAR_INSET_Y_PX;
        let bar_height = (m.height - 2.0 * BAR_INSET_Y_PX).max(4.0);

        match state.selected {
            None => {
                state.selected = Some(m.index);
                state.top = ScalarMotion::settled(rel_top);
                state.height = ScalarMotion::settled(bar_height);
            }
            Some(prev) if prev != m.index => {
                state.selected = Some(m.index);
                state.top.go(
                    rel_top,
                    RAIL_INDICATOR_DURATION,
                    MotionCurve::EaseOutCubic,
                    m.animate,
                    m.at,
                );
                state.height.go(
                    bar_height,
                    RAIL_INDICATOR_DURATION,
                    MotionCurve::EaseOutCubic,
                    m.animate,
                    m.at,
                );
            }
            Some(_) => {
                sync_scroll_or_resize(&mut state.top, rel_top);
                sync_scroll_or_resize(&mut state.height, bar_height);
            }
        }
        self.state.set(state);
    }

    fn sample_bar(
        &self,
        viewport_bounds: Bounds<Pixels>,
        animate: bool,
        now: Instant,
    ) -> Option<Bounds<Pixels>> {
        let mut state = self.state.get();
        state.selected?;
        let top = state.top.sample(animate, now).value;
        let height = state.height.sample(animate, now).value.max(0.0);
        let bar_top = viewport_bounds.origin.y + px(top);
        let bar_bottom = bar_top + px(height);
        let clipped_top = bar_top.max(viewport_bounds.top());
        let clipped_bottom = bar_bottom.min(viewport_bounds.bottom());
        let drawn = (clipped_bottom > clipped_top).then(|| {
            Bounds::new(
                point(viewport_bounds.origin.x, clipped_top),
                size(px(BAR_WIDTH_PX), clipped_bottom - clipped_top),
            )
        });
        state.drawn = drawn;
        self.state.set(state);
        drawn
    }

    /// Overlay element painting the left rail indicator inside `Sidebar`'s `AnimationLayer`.
    pub(super) fn painter(&self, color: Hsla) -> impl IntoElement {
        let track_fps = self.clone();
        let track_paint = self.clone();
        super::anim_layer::driven_painter(
            move || if track_fps.is_moving() { 60 } else { 0 },
            move |viewport_bounds, window, cx| {
                track_paint.reconcile(viewport_bounds);
                let Some(bar) = track_paint.sample_bar(
                    viewport_bounds,
                    ui_motion_enabled(cx),
                    cx.background_executor().now(),
                ) else {
                    return;
                };
                window.paint_quad(fill(bar, color).corner_radii(Corners {
                    top_left: px(0.),
                    top_right: px(BAR_RADIUS_PX),
                    bottom_right: px(BAR_RADIUS_PX),
                    bottom_left: px(0.),
                }));
            },
        )
        .absolute()
        .inset_0()
    }
}

fn sync_scroll_or_resize(motion: &mut ScalarMotion, next: f32) {
    let delta = next - motion.target();
    if delta.abs() <= JITTER_EPSILON_PX {
        return;
    }
    match motion {
        ScalarMotion::Settled(value) => *value = next,
        ScalarMotion::Moving { from, to, .. } => {
            *from += delta;
            *to = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RAIL_INDICATOR_DURATION, RailIndicatorTrack};
    use gpui_kit::{Bounds, Pixels, point, px, size};
    use quill::clock::Instant;
    use std::time::Duration;

    fn viewport() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(40.)), size(px(64.), px(400.)))
    }

    fn item_bounds(y: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(y)), size(px(64.), px(h)))
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn first_selection_snaps_without_waking_frames() {
        let t0 = Instant::now();
        let track = RailIndicatorTrack::default();
        track.record_selected(0, item_bounds(40., 56.), true, t0);
        track.reconcile(viewport());
        let bar = track.sample_bar(viewport(), true, t0).expect("bar");
        assert_eq!(f32::from(bar.origin.y), 48.);
        assert_eq!(f32::from(bar.size.height), 40.);
        assert!(!track.is_moving());
    }

    #[test]
    fn switching_folders_glides_and_settles_to_zero_fps() {
        let t0 = Instant::now();
        let track = RailIndicatorTrack::default();
        let vp = viewport();
        track.record_selected(0, item_bounds(40., 56.), true, t0);
        track.reconcile(vp);
        let _ = track.sample_bar(vp, true, t0);

        track.record_selected(2, item_bounds(152., 56.), true, t0 + ms(10));
        track.reconcile(vp);
        assert!(track.is_moving());

        let mid = track.sample_bar(vp, true, t0 + ms(100)).expect("mid");
        let mid_y = f32::from(mid.origin.y);
        assert!(mid_y > 48. && mid_y < 160., "mid_y={mid_y}");
        assert!(track.is_moving());

        let settled = track
            .sample_bar(vp, true, t0 + ms(10) + RAIL_INDICATOR_DURATION)
            .expect("settled");
        assert!((f32::from(settled.origin.y) - 160.).abs() < 1e-3);
        assert!(!track.is_moving());
    }

    #[test]
    fn mid_flight_reversal_runs_continuously() {
        let t0 = Instant::now();
        let track = RailIndicatorTrack::default();
        let vp = viewport();
        track.record_selected(0, item_bounds(40., 56.), true, t0);
        track.reconcile(vp);
        let _ = track.sample_bar(vp, true, t0);

        track.record_selected(3, item_bounds(208., 56.), true, t0);
        track.reconcile(vp);
        let half = track.sample_bar(vp, true, t0 + ms(90)).expect("half");
        let half_y = f32::from(half.origin.y);

        track.record_selected(1, item_bounds(96., 56.), true, t0 + ms(90));
        track.reconcile(vp);
        let at_rev = track.sample_bar(vp, true, t0 + ms(90)).expect("at_rev");
        assert!((f32::from(at_rev.origin.y) - half_y).abs() < 0.1);

        let done = track.sample_bar(vp, true, t0 + ms(300)).expect("done");
        assert!((f32::from(done.origin.y) - 104.).abs() < 1e-3);
        assert!(!track.is_moving());
    }

    #[test]
    fn scroll_updates_same_selection_without_lag_or_motion() {
        let t0 = Instant::now();
        let track = RailIndicatorTrack::default();
        let vp = viewport();
        track.record_selected(1, item_bounds(96., 56.), true, t0);
        track.reconcile(vp);
        let _ = track.sample_bar(vp, true, t0);

        track.record_selected(1, item_bounds(72., 56.), true, t0 + ms(20));
        track.reconcile(vp);
        let bar = track.sample_bar(vp, true, t0 + ms(20)).expect("scrolled");
        assert_eq!(f32::from(bar.origin.y), 80.);
        assert!(!track.is_moving());
    }

    #[test]
    fn reduced_motion_snaps_immediately() {
        let t0 = Instant::now();
        let track = RailIndicatorTrack::default();
        let vp = viewport();
        track.record_selected(0, item_bounds(40., 56.), false, t0);
        track.reconcile(vp);
        let _ = track.sample_bar(vp, false, t0);

        track.record_selected(2, item_bounds(152., 56.), false, t0 + ms(10));
        track.reconcile(vp);
        assert!(!track.is_moving());
        let bar = track.sample_bar(vp, false, t0 + ms(10)).expect("snapped");
        assert_eq!(f32::from(bar.origin.y), 160.);
    }
}
