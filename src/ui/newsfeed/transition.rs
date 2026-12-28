//! Smooth Collapsed <-> Expanded Newsfeed view-mode transition, reduced-motion
//! fallback, and card-anchored scroll preservation.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::motion::{
    ease_out_cubic as shared_ease_out_cubic, elapsed_since, lerp as shared_lerp, ui_motion_enabled,
};
use super::super::newsfeed_state::{
    NewsfeedCardMetrics, NewsfeedItemKey, NewsfeedScrollAnchor, PendingNewsfeedScroll,
    ViewModeTransition,
};
use gpui_kit::*;
use quill::clock::{Duration, Instant};
use quill::settings::NewsfeedViewMode;
use std::collections::HashMap;

/// Duration of the Collapsed <-> Expanded density transition (within 200-240 ms).
pub(super) const VIEW_MODE_TRANSITION_DURATION: Duration = Duration::from_millis(220);

/// Cubic ease-out curve for crisp, natural expansion and collapse.
pub(super) fn ease_out_cubic(t: f32) -> f32 {
    shared_ease_out_cubic(t)
}

/// Linear interpolation clamped to `t` in `0.0..=1.0`.
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    shared_lerp(a, b, t)
}

/// Canonical expansion factor for a settled `NewsfeedViewMode` (`0.0` or `1.0`).
pub(super) fn mode_expansion(mode: NewsfeedViewMode) -> f32 {
    match mode {
        NewsfeedViewMode::Collapsed => 0.0,
        NewsfeedViewMode::Expanded => 1.0,
    }
}

/// Whether the Collapsed <-> Expanded view transition may animate on screen.
pub(super) fn newsfeed_animations_enabled(cx: &App) -> bool {
    ui_motion_enabled(cx)
}

/// Per-frame visual sample of the Collapsed <-> Expanded transition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TransitionSample {
    /// Interpolated density progress (`0.0` = Collapsed, `1.0` = Expanded).
    pub expansion: f32,
    /// Eased progress within the active run (`0.0..=1.0`; `1.0` when settled).
    pub eased_t: f32,
    /// True while a transition frame is actively interpolating.
    pub active: bool,
    /// Target mode whose card content is laid out.
    pub target: NewsfeedViewMode,
}

impl ViewModeTransition {
    /// True while an animation between view modes is actively running.
    pub(crate) fn is_animating(&self) -> bool {
        matches!(self, Self::Animating { .. })
    }

    /// Current expansion scalar (`0.0..=1.0`) at `now`.
    pub(super) fn current_expansion(&self, settled_mode: NewsfeedViewMode, now: Instant) -> f32 {
        match self {
            Self::Idle => mode_expansion(settled_mode),
            Self::Animating {
                from,
                to,
                started,
                duration,
                ..
            } => {
                let raw = if duration.is_zero() {
                    1.0
                } else {
                    (elapsed_since(*started, now).as_secs_f32() / duration.as_secs_f32())
                        .clamp(0.0, 1.0)
                };
                lerp(*from, *to, ease_out_cubic(raw))
            }
        }
    }

    /// Starts (or reverses mid-flight) a transition toward `next_mode`.
    /// Returns `Idle` immediately when `animate` is false or mode is unchanged.
    pub(super) fn begin(
        current_mode: NewsfeedViewMode,
        next_mode: NewsfeedViewMode,
        animate: bool,
        now: Instant,
        from_heights: HashMap<NewsfeedItemKey, f32>,
        anchor: Option<NewsfeedScrollAnchor>,
        existing: &Self,
    ) -> Self {
        if !animate || current_mode == next_mode {
            return Self::Idle;
        }
        let from = existing.current_expansion(current_mode, now);
        let to = mode_expansion(next_mode);
        let scale = (to - from).abs().clamp(0.15, 1.0);
        Self::Animating {
            from,
            to,
            started: now,
            duration: crate::ui::motion::short(VIEW_MODE_TRANSITION_DURATION).mul_f32(scale),
            from_heights,
            anchor,
        }
    }

    /// Samples the transition at `now`, settling back to `Idle` once finished or
    /// when reduced motion turns on. Returns any anchor waiting for final sync.
    pub(super) fn sample(
        &mut self,
        settled_mode: NewsfeedViewMode,
        animate: bool,
        now: Instant,
    ) -> (TransitionSample, Option<NewsfeedScrollAnchor>) {
        match self {
            Self::Idle => (
                TransitionSample {
                    expansion: mode_expansion(settled_mode),
                    eased_t: 1.0,
                    active: false,
                    target: settled_mode,
                },
                None,
            ),
            Self::Animating {
                from,
                to,
                started,
                duration,
                anchor,
                ..
            } => {
                let raw = if !animate || duration.is_zero() {
                    1.0
                } else {
                    (elapsed_since(*started, now).as_secs_f32() / duration.as_secs_f32())
                        .clamp(0.0, 1.0)
                };
                if raw >= 1.0 {
                    let finished_anchor = *anchor;
                    *self = Self::Idle;
                    (
                        TransitionSample {
                            expansion: mode_expansion(settled_mode),
                            eased_t: 1.0,
                            active: false,
                            target: settled_mode,
                        },
                        finished_anchor,
                    )
                } else {
                    let eased_t = ease_out_cubic(raw);
                    (
                        TransitionSample {
                            expansion: lerp(*from, *to, eased_t),
                            eased_t,
                            active: true,
                            target: settled_mode,
                        },
                        None,
                    )
                }
            }
        }
    }
}

/// Computes the new vertical scroll offset (<= 0) needed so the anchor card's
/// top lands at `reading_top + desired_viewport_offset_y`.
pub(super) fn compute_anchor_scroll_offset(
    current_offset_y: f32,
    actual_card_y: f32,
    reading_top: f32,
    desired_viewport_offset_y: f32,
) -> f32 {
    let drift = actual_card_y - (reading_top + desired_viewport_offset_y);
    (current_offset_y - drift).min(0.0)
}

/// Predicts the height + gap change above `anchor_key` for this frame so scroll
/// compensation keeps the anchored card stationary in the same frame layout runs.
pub(super) fn predict_scroll_delta_above_anchor(
    outer_order: &[(NewsfeedItemKey, Bounds<Pixels>)],
    anchor_key: NewsfeedItemKey,
    from_heights: &HashMap<NewsfeedItemKey, f32>,
    natural_heights: impl Fn(NewsfeedItemKey) -> Option<f32>,
    eased_t: f32,
    prev_gap: f32,
    next_gap: f32,
) -> f32 {
    let mut delta = 0.0_f32;
    let gap_delta = next_gap - prev_gap;
    for (key, prev_bounds) in outer_order {
        if *key == anchor_key {
            break;
        }
        delta += gap_delta;
        if let (Some(&from_h), Some(to_h)) = (from_heights.get(key), natural_heights(*key)) {
            let next_h = lerp(from_h, to_h, eased_t).max(1.0);
            let prev_h = f32::from(prev_bounds.size.height);
            delta += next_h - prev_h;
        }
    }
    delta
}

/// Lightweight measurement wrapper recording outer card bounds and/or natural
/// mode height during prepaint without holding any long-lived `RefCell` borrow.
pub(super) struct MeasureNewsfeedCard {
    pub metrics: NewsfeedCardMetrics,
    pub key: NewsfeedItemKey,
    pub record_outer: bool,
    pub record_natural: Option<NewsfeedViewMode>,
    pub child: AnyElement,
}

impl Element for MeasureNewsfeedCard {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if self.record_outer {
            self.metrics.record_outer(self.key, bounds);
        }
        if let Some(mode) = self.record_natural {
            let height = f32::from(bounds.size.height).ceil();
            self.metrics.record_natural(self.key, mode, height);
        }
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

impl QuillApp {
    /// Visual top of the scrollable Newsfeed reading canvas (viewport origin +
    /// Floating top inset, if any).
    pub(super) fn newsfeed_reading_top(&self) -> f32 {
        f32::from(self.newsfeed.scroll.bounds().origin.y)
            + f32::from(self.newsfeed.last_top_inset.get())
    }

    /// Captures the current top-visible card anchor and scroll offset.
    pub(super) fn capture_newsfeed_top_anchor(&self) -> (Option<NewsfeedScrollAnchor>, f32) {
        let reading_top = self.newsfeed_reading_top();
        let anchor = self.newsfeed.card_metrics.top_visible_anchor(reading_top);
        let offset_y = f32::from(self.newsfeed.scroll.offset().y).min(0.0);
        (anchor, offset_y)
    }

    /// Reconciles `newsfeed.scroll` before rendering a frame so anchored reading
    /// position stays put across animated height changes, settled frames, and
    /// return navigation from a chat.
    pub(super) fn reconcile_newsfeed_scroll(
        &mut self,
        sample: &TransitionSample,
        next_gap: f32,
        finished_anchor: Option<NewsfeedScrollAnchor>,
        cx: &mut Context<Self>,
    ) {
        let reading_top = self.newsfeed_reading_top();
        let current_y = f32::from(self.newsfeed.scroll.offset().y);
        let prev_gap = self.newsfeed.last_list_gap.get();

        if let ViewModeTransition::Animating {
            from_heights,
            anchor: Some(anchor),
            ..
        } = &self.newsfeed.view_transition
        {
            let outer_order = self.newsfeed.card_metrics.outer_order_snapshot();
            let residual_drift = self
                .newsfeed
                .card_metrics
                .outer_bounds(anchor.key)
                .map_or(0.0, |b| {
                    f32::from(b.origin.y) - (reading_top + anchor.viewport_offset_y)
                });
            let predicted_delta = predict_scroll_delta_above_anchor(
                &outer_order,
                anchor.key,
                from_heights,
                |k| self.newsfeed.card_metrics.natural_height(k, sample.target),
                sample.eased_t,
                prev_gap,
                next_gap,
            );
            let total_delta = residual_drift + predicted_delta;
            if total_delta.abs() > 0.25 {
                let target_y = (current_y - total_delta).min(0.0);
                self.newsfeed.scroll.set_offset(point(px(0.), px(target_y)));
            }
            return;
        }

        if let Some(anchor) = finished_anchor {
            if let Some(bounds) = self.newsfeed.card_metrics.outer_bounds(anchor.key) {
                let target_y = compute_anchor_scroll_offset(
                    current_y,
                    f32::from(bounds.origin.y),
                    reading_top,
                    anchor.viewport_offset_y,
                );
                if (target_y - current_y).abs() > 0.5 {
                    self.newsfeed.scroll.set_offset(point(px(0.), px(target_y)));
                }
            }
            self.newsfeed.pending_scroll_restore = Some(PendingNewsfeedScroll {
                anchor: Some(anchor),
                fallback_offset_y: None,
                remaining_frames: 1,
            });
            self.request_animation_tick(60, cx);
            return;
        }

        let Some(mut pending) = self.newsfeed.pending_scroll_restore.take() else {
            return;
        };

        if let Some(anchor) = pending.anchor
            && let Some(bounds) = self.newsfeed.card_metrics.outer_bounds(anchor.key)
        {
            let target_y = compute_anchor_scroll_offset(
                current_y,
                f32::from(bounds.origin.y),
                reading_top,
                anchor.viewport_offset_y,
            );
            if (target_y - current_y).abs() > 0.5 {
                self.newsfeed.scroll.set_offset(point(px(0.), px(target_y)));
                pending.fallback_offset_y = None;
                pending.remaining_frames = pending.remaining_frames.saturating_sub(1);
                if pending.remaining_frames > 0 {
                    self.newsfeed.pending_scroll_restore = Some(pending);
                    self.request_animation_tick(60, cx);
                }
            }
            return;
        }

        if let Some(fallback_y) = pending.fallback_offset_y.take() {
            let clamped = fallback_y.min(0.0);
            if (clamped - current_y).abs() > 0.5 {
                self.newsfeed.scroll.set_offset(point(px(0.), px(clamped)));
            }
        }
        pending.remaining_frames = pending.remaining_frames.saturating_sub(1);
        if pending.remaining_frames > 0 {
            self.newsfeed.pending_scroll_restore = Some(pending);
            self.request_animation_tick(60, cx);
        }
    }

    /// Wraps a rendered feed card so its outer bounds and natural mode height
    /// are measured, and interpolates height + opacity smoothly during
    /// `ViewModeTransition::Animating` without blocking Glass vibrancy.
    pub(super) fn wrap_animated_newsfeed_card(
        &self,
        key: NewsfeedItemKey,
        view_mode: NewsfeedViewMode,
        sample: &TransitionSample,
        card: AnyElement,
    ) -> AnyElement {
        let metrics = self.newsfeed.card_metrics.clone();
        if !sample.active {
            return MeasureNewsfeedCard {
                metrics,
                key,
                record_outer: true,
                record_natural: Some(view_mode),
                child: card,
            }
            .into_any_element();
        }

        let from_h = match &self.newsfeed.view_transition {
            ViewModeTransition::Animating { from_heights, .. } => from_heights.get(&key).copied(),
            ViewModeTransition::Idle => None,
        };
        let to_h = metrics.natural_height(key, view_mode);
        let animated_h = match (from_h, to_h) {
            (Some(from), Some(to)) => Some(lerp(from, to, sample.eased_t).max(1.0)),
            (Some(from), None) => Some(from.max(1.0)),
            _ => None,
        };
        let content_opacity = 0.62 + 0.38 * sample.eased_t;

        let inner_measured = MeasureNewsfeedCard {
            metrics: metrics.clone(),
            key,
            record_outer: false,
            record_natural: Some(view_mode),
            child: card,
        };

        let container = match animated_h {
            Some(h) => div()
                .relative()
                .w_full()
                .flex_none()
                .overflow_hidden()
                .rounded_lg()
                .h(px(h))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .opacity(content_opacity)
                        .child(inner_measured),
                )
                .into_any_element(),
            None => div()
                .w_full()
                .opacity(content_opacity)
                .child(inner_measured)
                .into_any_element(),
        };

        MeasureNewsfeedCard {
            metrics,
            key,
            record_outer: true,
            record_natural: None,
            child: container,
        }
        .into_any_element()
    }
}
