//! A chart's interaction state, kept per chart with
//! `Window::use_keyed_state` (notifying it redraws the panel): which
//! lines are on, the range the kit slider under the chart selects, the
//! point the pointer or the keyboard is on, and the pie a percentage
//! chart zooms into (tdesktop `ChartWidget`, `processLocalZoom`).

use super::series::{Point, points};
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::*;
use quill::stat_chart::{ChartKind, StatChart, local_zoom_window, toggle_line};
use std::cell::Cell;
use std::rc::Rc;

/// Points built for one set of lines and one range.
#[derive(Default)]
struct PointsCache {
    key: Option<(Vec<bool>, usize, usize)>,
    points: Rc<Vec<Point>>,
}

impl PointsCache {
    fn get(
        &mut self,
        chart: &StatChart,
        kind: ChartKind,
        enabled: &[bool],
        first: usize,
        last: usize,
    ) -> Rc<Vec<Point>> {
        let fresh = self
            .key
            .as_ref()
            .is_some_and(|(on, a, b)| on.as_slice() == enabled && *a == first && *b == last);
        if !fresh {
            self.points = Rc::new(points(chart, kind, enabled, first, last));
            self.key = Some((enabled.to_vec(), first, last));
        }
        self.points.clone()
    }
}

/// A percentage chart zoomed into a pie of a few days.
pub(super) struct PieZoom {
    /// The days the pie's slider spans.
    pub window: (usize, usize),
    /// The selected days, as x indices.
    pub slider: Entity<SliderState>,
    /// Redraws on a move; dropped with the pie.
    _changes: Subscription,
}

/// What the plot shows besides the lines: nothing picked, a point picked
/// with the arrow keys, or the pie a percentage chart zoomed into. One
/// value, so a point readout can never sit over a pie.
pub(super) enum ChartFocus {
    Plot,
    /// The point picked with the arrow keys.
    Point(usize),
    Pie(PieZoom),
}

/// The range slider with its subscription, so they drop together.
pub(super) struct RangeSelector {
    pub slider: Entity<SliderState>,
    _changes: Subscription,
}

pub(super) struct ChartState {
    chart: Rc<StatChart>,
    kind: ChartKind,
    pub(super) enabled: Vec<bool>,
    /// The visible range as x indices; `None` when the chart has no
    /// range selector.
    pub(super) range: Option<RangeSelector>,
    /// The point the kit tooltip shows, set while the tooltip draws;
    /// a click on the plot zooms into it.
    pub(super) hovered: Rc<Cell<Option<usize>>>,
    pub(super) picked: ChartFocus,
    pub(super) focus: FocusHandle,
    /// The visible points and the whole period's, built once per change
    /// of lines or range rather than on every hover frame.
    shown_points: PointsCache,
    all_points: PointsCache,
}

/// A range slider over x indices `min..=max` starting at `value`.
fn index_slider(
    min: usize,
    max: usize,
    value: (usize, usize),
    cx: &mut App,
) -> Entity<SliderState> {
    cx.new(|_| {
        SliderState::new()
            .min(min as f32)
            .max(max as f32)
            .step(1.0)
            .default_value((value.0 as f32, value.1 as f32))
    })
}

/// The indices a range slider holds, clamped to `min..=max` and ordered.
fn slider_indices(slider: &SliderState, min: usize, max: usize) -> (usize, usize) {
    let (a, b) = match slider.value() {
        SliderValue::Range(a, b) => (a, b),
        SliderValue::Single(v) => (v, v),
    };
    let index = |v: f32| {
        let v = if v.is_finite() {
            v.round().max(0.0)
        } else {
            0.0
        };
        (v as usize).clamp(min, max)
    };
    let (a, b) = (index(a), index(b));
    (a.min(b), a.max(b))
}

impl ChartState {
    pub(super) fn new(chart: &Rc<StatChart>, kind: ChartKind, cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            chart: chart.clone(),
            kind,
            enabled: chart.lines.iter().map(|l| !l.hidden_on_start).collect(),
            range: None,
            hovered: Rc::new(Cell::new(None)),
            picked: ChartFocus::Plot,
            focus: cx.focus_handle(),
            shown_points: PointsCache::default(),
            all_points: PointsCache::default(),
        };
        state.reset_range(None, cx);
        state
    }

    fn reset_range(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let len = self.chart.x.len();
        if self.chart.footer_hidden || len < 2 {
            self.range = None;
            return;
        }
        let back = len - 1;
        let (first, last) = self.chart.default_zoom;
        let (first, last) = (first.min(back), last.min(back));
        let (lo, hi) = (first.min(last), first.max(last));
        if let Some(range) = &self.range
            && let Some(window) = window
        {
            range.slider.update(cx, |slider, cx| {
                slider.set_max(back as f32, window, cx);
                slider.set_value((lo as f32, hi as f32), window, cx);
            });
            return;
        }
        let slider = index_slider(0, back, (lo, hi), cx);
        let changes = cx.subscribe(&slider, |state, _, _: &SliderEvent, cx| {
            state.clear_key_point(cx);
            cx.notify();
        });
        self.range = Some(RangeSelector {
            slider,
            _changes: changes,
        });
    }

    /// Called on every render: a refreshed graph of different data
    /// updates its range slider in-place when one already exists.
    pub(super) fn sync(
        &mut self,
        chart: &Rc<StatChart>,
        kind: ChartKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if Rc::ptr_eq(&self.chart, chart) && self.kind == kind {
            return;
        }
        let same = *self.chart == **chart && self.kind == kind;
        self.chart = chart.clone();
        if !same {
            self.kind = kind;
            self.enabled = chart.lines.iter().map(|l| !l.hidden_on_start).collect();
            self.picked = ChartFocus::Plot;
            self.reset_range(Some(window), cx);
        }
        self.shown_points = PointsCache::default();
        self.all_points = PointsCache::default();
    }

    /// The points from `first` to `last` with the current lines.
    pub(super) fn shown_points(&mut self, first: usize, last: usize) -> Rc<Vec<Point>> {
        self.shown_points
            .get(&self.chart, self.kind, &self.enabled, first, last)
    }

    /// The whole period's points with the current lines.
    pub(super) fn all_points(&mut self) -> Rc<Vec<Point>> {
        let back = self.chart.x.len().saturating_sub(1);
        self.all_points
            .get(&self.chart, self.kind, &self.enabled, 0, back)
    }

    /// The first and last point shown.
    pub(super) fn visible(&self, cx: &App) -> (usize, usize) {
        let back = self.chart.x.len().saturating_sub(1);
        let Some(range) = self.range.as_ref() else {
            return (0, back);
        };
        let (first, last) = slider_indices(range.slider.read(cx), 0, back);
        // One point is no range: keep at least two in view.
        if first == last && back > 0 {
            if last < back {
                (first, last + 1)
            } else {
                (first.saturating_sub(1), last)
            }
        } else {
            (first, last)
        }
    }

    /// Switch line `index` on or off; the last line shown stays on.
    pub(super) fn toggle_line(&mut self, index: usize, cx: &mut Context<Self>) {
        if toggle_line(&mut self.enabled, index) {
            cx.notify();
        }
    }

    /// Move the keyboard's point by `delta` within the visible range.
    pub(super) fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (first, last) = self.visible(cx);
        let next = match self.picked {
            ChartFocus::Pie(_) => return,
            ChartFocus::Point(at) => at.saturating_add_signed(delta).clamp(first, last),
            ChartFocus::Plot if delta < 0 => last,
            ChartFocus::Plot => first,
        };
        self.picked = ChartFocus::Point(next);
        cx.notify();
    }

    /// The point picked with the arrow keys, if any.
    pub(super) fn key_point(&self) -> Option<usize> {
        match self.picked {
            ChartFocus::Point(at) => Some(at),
            ChartFocus::Plot | ChartFocus::Pie(_) => None,
        }
    }

    /// The pie the chart zoomed into, if any.
    pub(super) fn pie(&self) -> Option<&PieZoom> {
        match &self.picked {
            ChartFocus::Pie(pie) => Some(pie),
            ChartFocus::Plot | ChartFocus::Point(_) => None,
        }
    }

    pub(super) fn clear_key_point(&mut self, cx: &mut Context<Self>) {
        if matches!(self.picked, ChartFocus::Point(_)) {
            self.picked = ChartFocus::Plot;
            cx.notify();
        }
    }

    /// Whether a click zooms into a pie here instead of asking the
    /// server (tdesktop: percentage charts with a range selector).
    pub(super) fn zooms_locally(&self) -> bool {
        self.kind == ChartKind::StackLinear && self.range.is_some() && self.chart.x.len() > 2
    }

    /// Turn the areas into a pie of the day at `index` and the days
    /// around it.
    pub(super) fn enter_pie(&mut self, index: usize, cx: &mut Context<Self>) {
        let window = local_zoom_window(self.chart.x.len(), index);
        let at = index.clamp(window.0, window.1);
        let slider = index_slider(window.0, window.1, (at, at), cx);
        let changes = cx.subscribe(&slider, |_, _, _: &SliderEvent, cx| cx.notify());
        self.picked = ChartFocus::Pie(PieZoom {
            window,
            slider,
            _changes: changes,
        });
        cx.notify();
    }

    pub(super) fn exit_pie(&mut self, cx: &mut Context<Self>) {
        if matches!(self.picked, ChartFocus::Pie(_)) {
            self.picked = ChartFocus::Plot;
            cx.notify();
        }
    }

    /// The days the pie sums.
    pub(super) fn pie_days(&self, cx: &App) -> Option<(usize, usize)> {
        let pie = self.pie()?;
        Some(slider_indices(
            pie.slider.read(cx),
            pie.window.0,
            pie.window.1,
        ))
    }
}
