//! Classic folder-tab sliding underline drawn on the sidebar's `AnimationLayer`.
//!
//! Classic places the active tab's underline in `folder-tabs` inside `Sidebar`,
//! which is a cached `AppSlice`. Driving a `TabBar` spring inside `Sidebar`
//! would re-render the cached `Sidebar` — including all chat rows — on every
//! animation frame. Instead, `TabBar::on_selected_bounds` records the selected
//! tab's prepainted bounds, and [`UnderlineTrack`] steps the spring physics
//! inside `Sidebar`'s live `AnimationLayer` until settled (`0` fps when idle).
#![deny(clippy::indexing_slicing)]

use gpui_kit::*;
use quill::clock::Instant;
use std::cell::Cell;
use std::rc::Rc;

/// Matches `MotionTokens::default().spring_move` (`response = 280ms`, `damping = 0.85`).
const RESPONSE_SECS: f32 = 0.28;
const DAMPING_RATIO: f32 = 0.85;
const SUBSTEP_SECS: f32 = 0.001;
const MAX_DT_SECS: f32 = 0.05;
const POS_EPSILON_PX: f32 = 0.25;
const VEL_EPSILON_PX_S: f32 = 1.0;
const JITTER_EPSILON_PX: f32 = 0.5;

#[derive(Clone, Copy)]
struct MeasuredTab {
    index: usize,
    origin_x: f32,
    width: f32,
    animate: bool,
    at: Instant,
}

#[derive(Clone, Copy, Default)]
enum UnderlineMotion {
    #[default]
    Unmeasured,
    Settled {
        left: f32,
        width: f32,
    },
    Springing {
        left: f32,
        left_v: f32,
        target_left: f32,
        width: f32,
        width_v: f32,
        target_width: f32,
        last_step: Instant,
    },
}

#[derive(Clone, Copy, Default)]
struct UnderlineState {
    selected: Option<usize>,
    motion: UnderlineMotion,
    measured: Option<MeasuredTab>,
    drawn: Option<Bounds<Pixels>>,
}

/// Coordinates the Classic folder-tab underline across `Sidebar` prepaints and
/// live `AnimationLayer` paints without `RefCell` borrows.
#[derive(Clone, Default)]
pub(super) struct UnderlineTrack {
    state: Rc<Cell<UnderlineState>>,
}

impl UnderlineTrack {
    /// Record the selected tab's prepainted window bounds during `Sidebar` prepaint.
    pub(super) fn record_selected(
        &self,
        index: usize,
        tab_bounds: Bounds<Pixels>,
        animate: bool,
        at: Instant,
    ) {
        let width = f32::from(tab_bounds.size.width);
        if width <= 0.0 {
            return;
        }
        let mut state = self.state.get();
        state.measured = Some(MeasuredTab {
            index,
            origin_x: f32::from(tab_bounds.origin.x),
            width,
            animate,
            at,
        });
        self.state.set(state);
    }

    /// Clear tracked motion when leaving the Classic underline style.
    pub(super) fn reset(&self) {
        self.state.set(UnderlineState::default());
    }

    #[cfg(test)]
    pub(super) fn drawn_bounds(&self) -> Option<Bounds<Pixels>> {
        self.state.get().drawn
    }

    fn reconcile(&self, strip_bounds: Bounds<Pixels>) {
        let mut state = self.state.get();
        let Some(m) = state.measured.take() else {
            return;
        };
        let rel_left = m.origin_x - f32::from(strip_bounds.origin.x);
        let new_width = m.width;

        if matches!(state.motion, UnderlineMotion::Unmeasured) || state.selected.is_none() {
            state.selected = Some(m.index);
            state.motion = UnderlineMotion::Settled {
                left: rel_left,
                width: new_width,
            };
            self.state.set(state);
            return;
        }

        if state.selected != Some(m.index) {
            state.selected = Some(m.index);
            state.motion = if m.animate {
                let (cur_left, cur_left_v, cur_width, cur_width_v) = match state.motion {
                    UnderlineMotion::Unmeasured => (rel_left, 0.0, new_width, 0.0),
                    UnderlineMotion::Settled { left, width } => (left, 0.0, width, 0.0),
                    UnderlineMotion::Springing {
                        left,
                        left_v,
                        width,
                        width_v,
                        ..
                    } => (left, left_v, width, width_v),
                };
                UnderlineMotion::Springing {
                    left: cur_left,
                    left_v: cur_left_v,
                    target_left: rel_left,
                    width: cur_width,
                    width_v: cur_width_v,
                    target_width: new_width,
                    last_step: m.at,
                }
            } else {
                UnderlineMotion::Settled {
                    left: rel_left,
                    width: new_width,
                }
            };
            self.state.set(state);
            return;
        }

        match &mut state.motion {
            UnderlineMotion::Unmeasured => {
                state.motion = UnderlineMotion::Settled {
                    left: rel_left,
                    width: new_width,
                };
            }
            UnderlineMotion::Settled { left, width } => {
                if (rel_left - *left).abs() > JITTER_EPSILON_PX
                    || (new_width - *width).abs() > JITTER_EPSILON_PX
                {
                    *left = rel_left;
                    *width = new_width;
                }
            }
            UnderlineMotion::Springing {
                target_left,
                target_width,
                ..
            } => {
                if (rel_left - *target_left).abs() > JITTER_EPSILON_PX
                    || (new_width - *target_width).abs() > JITTER_EPSILON_PX
                {
                    *target_left = rel_left;
                    *target_width = new_width;
                }
            }
        }
        self.state.set(state);
    }

    fn advance(&self, now: Instant) -> Option<(f32, f32)> {
        let mut state = self.state.get();
        let result = match state.motion {
            UnderlineMotion::Unmeasured => None,
            UnderlineMotion::Settled { left, width } => Some((left, width)),
            UnderlineMotion::Springing {
                mut left,
                mut left_v,
                target_left,
                mut width,
                mut width_v,
                target_width,
                last_step,
            } => {
                let dt = now
                    .saturating_duration_since(last_step)
                    .as_secs_f32()
                    .min(MAX_DT_SECS);
                if dt > 0.0 {
                    step_spring(
                        &mut left,
                        &mut left_v,
                        target_left,
                        &mut width,
                        &mut width_v,
                        target_width,
                        dt,
                    );
                }
                let settled = (left - target_left).abs() < POS_EPSILON_PX
                    && left_v.abs() < VEL_EPSILON_PX_S
                    && (width - target_width).abs() < POS_EPSILON_PX
                    && width_v.abs() < VEL_EPSILON_PX_S;
                if settled {
                    state.motion = UnderlineMotion::Settled {
                        left: target_left,
                        width: target_width,
                    };
                    Some((target_left, target_width))
                } else {
                    state.motion = UnderlineMotion::Springing {
                        left,
                        left_v,
                        target_left,
                        width,
                        width_v,
                        target_width,
                        last_step: now,
                    };
                    Some((left, width))
                }
            }
        };
        self.state.set(state);
        result
    }

    /// Build the overlay element that draws the underline in `Sidebar`'s `AnimationLayer`.
    pub(super) fn painter(&self, color: Hsla, mark: quill::style::TabSizes) -> impl IntoElement {
        let track_fps = self.clone();
        let track_paint = self.clone();
        super::anim_layer::driven_painter(
            move || match track_fps.state.get().motion {
                UnderlineMotion::Springing { .. } => 60,
                UnderlineMotion::Unmeasured | UnderlineMotion::Settled { .. } => 0,
            },
            move |strip_bounds, window, cx| {
                track_paint.reconcile(strip_bounds);
                let Some((left, width)) = track_paint.advance(cx.background_executor().now())
                else {
                    return;
                };
                if width <= 0.0 {
                    return;
                }
                let bar = Bounds::new(
                    point(
                        strip_bounds.origin.x + px(left),
                        strip_bounds.bottom() - px(mark.mark_height),
                    ),
                    size(px(width), px(mark.mark_height)),
                );
                let mut state = track_paint.state.get();
                state.drawn = Some(bar);
                track_paint.state.set(state);
                window.paint_quad(fill(bar, color).corner_radii(px(mark.mark_radius())));
            },
        )
        .absolute()
        .inset_0()
    }
}

fn step_spring(
    left: &mut f32,
    left_v: &mut f32,
    target_left: f32,
    width: &mut f32,
    width_v: &mut f32,
    target_width: f32,
    dt: f32,
) {
    let omega = (2.0 * std::f32::consts::PI) / RESPONSE_SECS;
    let stiffness = omega * omega;
    let damping = 2.0 * DAMPING_RATIO * omega;
    let mut remaining = dt;
    while remaining > 0.0 {
        let h = remaining.min(SUBSTEP_SECS);
        let acc_l = stiffness * (target_left - *left) - damping * *left_v;
        *left_v += acc_l * h;
        *left += *left_v * h;

        let acc_w = stiffness * (target_width - *width) - damping * *width_v;
        *width_v += acc_w * h;
        *width += *width_v * h;

        remaining -= h;
    }
}
