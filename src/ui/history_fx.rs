//! Telegram Desktop history-view polish: the floating date pill that shows
//! while scrolling, the jump-target highlight fade, and the reveal of new
//! messages at the bottom (`motion.rs` holds the timing).
//!
//! Both are driven by stored `Instant`s and the shared frame clock
//! (`QuillApp::request_animation_tick`) only while they are visible — never
//! GPUI `with_animation`, which would redraw the app at display rate.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::motion::{
    MotionState, PULSE_ARRIVE_DURATION, PULSE_HOLD_DURATION, PULSE_RELEASE_DURATION,
    PULSE_STATIC_HOLD_DURATION, PulseMotion, ui_motion_enabled,
};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::clock::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// Whether the older and the newer page are due, `above` and `below` being
/// how far the viewport is from the loaded window's ends.
pub(super) fn preload_due(above: Pixels, below: Pixels, viewport: Pixels) -> (bool, bool) {
    let lead = viewport * PRELOAD_SCREENS;
    (above <= lead, below <= lead)
}

/// A history row painted last frame: `(row, bounds, starts its day)`.
pub(crate) type ScrollProbeRow = (usize, Bounds<Pixels>, bool);

/// `historyScrollDateHideTimeout`.
const DATE_HIDE_AFTER: Duration = Duration::from_millis(1000);
/// tdesktop keeps the pill longer right after the day changed.
const DATE_HIDE_AFTER_DAY_CHANGE: Duration = Duration::from_millis(3000);
/// `historyDateFadeDuration`.
const DATE_FADE: Duration = Duration::from_millis(200);
/// tdesktop `kPreloadHeightsCount`: the next page is asked for while this
/// many screens are still left toward that end.
const PRELOAD_SCREENS: f32 = 3.;

/// Strongest tint of the jump highlight (alpha of the primary color).
const JUMP_PEAK_ALPHA: f32 = 0.24;

/// State of the active jump-to-message highlight pulse for a given jump serial.
#[derive(Clone, Copy, Debug)]
pub(crate) struct JumpHighlight {
    pub(crate) serial: u64,
    pub(crate) pulse: PulseMotion,
}

impl JumpHighlight {
    pub(crate) fn start(serial: u64, animate: bool, now: Instant) -> Self {
        Self {
            serial,
            pulse: PulseMotion::start(
                animate,
                now,
                PULSE_ARRIVE_DURATION,
                PULSE_HOLD_DURATION,
                PULSE_RELEASE_DURATION,
                PULSE_STATIC_HOLD_DURATION,
            ),
        }
    }
}

/// Opacity factor (0..=1) of the jump highlight `elapsed` after the jump.
#[cfg(test)]
pub(crate) fn jump_fade(elapsed: Duration) -> f32 {
    let hold_end = PULSE_ARRIVE_DURATION + PULSE_HOLD_DURATION;
    let total = hold_end + PULSE_RELEASE_DURATION;
    if elapsed < PULSE_ARRIVE_DURATION {
        super::motion::ease_out_cubic(super::motion::progress(elapsed, PULSE_ARRIVE_DURATION))
    } else if elapsed < hold_end {
        1.0
    } else if elapsed < total {
        let fade_elapsed = elapsed.saturating_sub(hold_end);
        1.0 - super::motion::ease_out_cubic(super::motion::progress(
            fade_elapsed,
            PULSE_RELEASE_DURATION,
        ))
    } else {
        0.0
    }
}

/// Whether the highlight still needs frames.
#[cfg(test)]
pub(crate) fn jump_fade_active(elapsed: Duration) -> bool {
    elapsed < PULSE_ARRIVE_DURATION + PULSE_HOLD_DURATION + PULSE_RELEASE_DURATION
}

/// How long a reaction takes to fly up from its message.
pub(crate) const REACTION_FLY_DURATION: Duration = Duration::from_millis(520);

/// A reaction just added to a message (the fly animation).
#[derive(Clone, Debug)]
pub(crate) struct ReactionFly {
    pub chat_id: i64,
    pub message_id: i64,
    pub glyph: SharedString,
    pub started: Instant,
}

/// One frame of the fly: glyph scale, rise in px and opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReactionFlyFrame {
    pub scale: f32,
    pub rise: f32,
    pub alpha: f32,
}

/// The fly at `elapsed` (tdesktop `ReactionFlyAnimation`: the reaction
/// pops out bigger, drifts up and fades). `None` once finished, so the
/// frame clock stops. Reduced motion skips it entirely.
pub(crate) fn reaction_fly_frame(elapsed: Duration, reduced: bool) -> Option<ReactionFlyFrame> {
    if reduced || elapsed >= REACTION_FLY_DURATION {
        return None;
    }
    let t = elapsed.as_secs_f32() / REACTION_FLY_DURATION.as_secs_f32();
    let pop = super::motion::ease_out_circ((t / 0.35).min(1.));
    let fade = ((1. - t) / 0.45).clamp(0., 1.);
    Some(ReactionFlyFrame {
        scale: 0.6 + 0.9 * pop,
        rise: 56. * super::motion::ease_out_circ(t),
        alpha: fade,
    })
}

/// Reads the painted height of freshly arrived rows for the reveal.
pub(crate) struct RevealProbe {
    first_row: Option<usize>,
    measure: Rc<Cell<f32>>,
    fills: Rc<Cell<bool>>,
}

impl RevealProbe {
    /// Rows painted this frame: when every row from the first arrival to
    /// the last (`count` rows in all) is among them, their summed height is
    /// what the reveal has to hide (plus the 4 px gap under each).
    pub(crate) fn note(&self, rows: &[ScrollProbeRow], count: usize, viewport_top: Pixels) {
        // Row 0 sitting at the top edge: the list is short (or scrolled to
        // its start), so nothing is pinned to the bottom to reveal against.
        if !rows.is_empty() {
            self.fills.set(
                !rows
                    .iter()
                    .any(|(ix, bounds, _)| *ix == 0 && bounds.top() >= viewport_top),
            );
        }
        let Some(first) = self.first_row else {
            return;
        };
        let (mut seen, mut height) = (0, 0.);
        for (ix, bounds, _) in rows {
            if *ix >= first && *ix < count {
                seen += 1;
                height += f32::from(bounds.size.height) + 4.;
            }
        }
        if seen > 0 && seen == count.saturating_sub(first) {
            self.measure.set(height);
        }
    }
}

impl MotionState {
    pub(crate) fn reveal_probe(&self) -> RevealProbe {
        RevealProbe {
            first_row: self.reveal.get().map(|r| r.first_row),
            measure: self.reveal_measure.clone(),
            fills: self.list_fills.clone(),
        }
    }
}

/// The history viewport during a reveal. `reveal` is `(shift, extra)` from
/// `MotionState::reveal_now`: the list is laid out `extra` px taller than
/// the window and slid down by `shift`, so the new rows rise out of the
/// bottom edge while the older ones glide up. At rest it is a plain filler.
pub(crate) fn reveal_viewport(
    reveal: Option<(f32, f32)>,
    scroller: impl IntoElement,
) -> impl IntoElement {
    let (shift, extra) = reveal.unwrap_or_default();
    div().relative().flex_1().min_h_0().overflow_hidden().child(
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(shift - extra))
            .bottom(px(-shift))
            .child(scroller),
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DateMotion {
    Hidden,
    Fading,
    Still { until_fade: Duration },
}

/// Where the floating date pill stands. `Showing` runs from the first
/// scroll until its hold ran out (`ScrollDate::settle` ends it, with its
/// timer and the row it covers); the next scroll after that starts a new
/// one.
#[derive(Default)]
enum PillStage {
    #[default]
    Hidden,
    Showing(Showing),
}

struct Showing {
    since: Instant,
    last_scroll: Instant,
    hide_after: Duration,
    /// Redraws the pill when its fade-out is due (tdesktop's
    /// `_scrollDateHideTimer`); the task clears itself when it fires.
    wake: Option<Task<()>>,
    /// The row whose own day pill the floating one stands in for while it
    /// shows: that row draws its pill's place empty, so one pill shows
    /// (tdesktop paints the top row's date once, sticky).
    covered_row: Option<usize>,
}

/// What the floating date pill shows, and until when.
#[derive(Default)]
pub(crate) struct ScrollDate {
    pill: PillStage,
    /// Day of the row at the top of the viewport (None: unknown).
    pub(crate) top_label: Option<String>,
    /// The top row starts its day, so an inline separator is on screen.
    pub(crate) separator_at_top: bool,
}

impl ScrollDate {
    /// The list scrolled at `now`.
    pub(crate) fn scrolled(&mut self, now: Instant, day_changed: bool) {
        if self.opacity(now) <= 0. {
            self.pill = PillStage::Showing(Showing {
                since: now,
                last_scroll: now,
                hide_after: DATE_HIDE_AFTER,
                wake: None,
                covered_row: None,
            });
        }
        if let PillStage::Showing(showing) = &mut self.pill {
            if day_changed {
                showing.hide_after = DATE_HIDE_AFTER_DAY_CHANGE;
            }
            showing.last_scroll = now;
        }
    }

    /// The hold ran out: the pill is gone, and so are its timer and the
    /// row it covered. Run at every draw of the pill.
    pub(crate) fn settle(&mut self, now: Instant) {
        if self.motion(now) == DateMotion::Hidden {
            self.pill = PillStage::Hidden;
        }
    }

    /// The row the floating pill covers while it is up.
    pub(crate) fn covered_row(&self) -> Option<usize> {
        match &self.pill {
            PillStage::Showing(showing) => showing.covered_row,
            PillStage::Hidden => None,
        }
    }

    /// Record the row the drawn pill covers (`None`: no pill is drawn).
    fn cover(&mut self, row: Option<usize>) {
        if let PillStage::Showing(showing) = &mut self.pill {
            showing.covered_row = row;
        }
    }

    /// The day under the top edge changed while the pill is up.
    pub(crate) fn hold_for_day_change(&mut self) {
        if let PillStage::Showing(showing) = &mut self.pill {
            showing.hide_after = DATE_HIDE_AFTER_DAY_CHANGE;
        }
    }

    /// The timer that redraws the pill at its fade-out runs.
    fn wake_armed(&self) -> bool {
        matches!(
            &self.pill,
            PillStage::Showing(Showing { wake: Some(_), .. })
        )
    }

    fn arm_wake(&mut self, task: Task<()>) {
        if let PillStage::Showing(showing) = &mut self.pill {
            showing.wake = Some(task);
        }
    }

    fn wake_fired(&mut self) {
        if let PillStage::Showing(showing) = &mut self.pill {
            showing.wake = None;
        }
    }

    /// 0 while hidden, fading in and out around the visible stretch.
    pub(crate) fn opacity(&self, now: Instant) -> f32 {
        let PillStage::Showing(showing) = &self.pill else {
            return 0.;
        };
        let remaining = (showing.last_scroll + showing.hide_after).saturating_duration_since(now);
        let fade_in = (now.saturating_duration_since(showing.since).as_secs_f32()
            / DATE_FADE.as_secs_f32())
        .min(1.);
        let fade_out = (remaining.as_secs_f32() / DATE_FADE.as_secs_f32()).min(1.);
        fade_in.min(fade_out)
    }

    pub(crate) fn motion(&self, now: Instant) -> DateMotion {
        let PillStage::Showing(showing) = &self.pill else {
            return DateMotion::Hidden;
        };
        let remaining = (showing.last_scroll + showing.hide_after).saturating_duration_since(now);
        if remaining.is_zero() {
            return DateMotion::Hidden;
        }
        let until_fade = remaining.saturating_sub(DATE_FADE);
        if now.saturating_duration_since(showing.since) < DATE_FADE || until_fade.is_zero() {
            return DateMotion::Fading;
        }
        DateMotion::Still { until_fade }
    }
}

impl QuillApp {
    /// Highlight tint for a jump target at render time: asks for frames only
    /// while the pulse runs (and zero ticks under reduced motion). `None` once finished.
    pub(super) fn jump_highlight_alpha(&self, cx: &mut Context<Self>) -> Option<f32> {
        let mut highlight = self.history.highlight_fade.get()?;
        let animate = ui_motion_enabled(cx);
        let now = cx.background_executor().now();
        let sample = highlight.pulse.sample(animate, now);
        // Keep `serial` stored after `Idle` so the same jump does not re-trigger.
        self.history.highlight_fade.set(Some(highlight));
        if !sample.active {
            return None;
        }
        if sample.needs_tick {
            self.request_animation_tick(60, cx);
        }
        Some(sample.intensity * JUMP_PEAK_ALPHA)
    }

    /// The fly of a reaction just added to this message, if it runs
    /// (asks for frames only while it does; none for reduced motion).
    pub(super) fn reaction_fly_for(
        &self,
        chat_id: i64,
        message_id: i64,
        cx: &mut Context<Self>,
    ) -> Option<(SharedString, ReactionFlyFrame)> {
        let fly = self.history.reaction_fly.take()?;
        let elapsed = super::motion::elapsed_since(fly.started, Instant::now());
        // The run is over (or skipped for reduced motion): the fly is not
        // put back, so it ends with its animation.
        let frame = reaction_fly_frame(elapsed, cx.reduce_motion())?;
        let hit = fly.chat_id == chat_id && fly.message_id == message_id;
        let glyph = fly.glyph.clone();
        self.history.reaction_fly.set(Some(fly));
        if !hit {
            return None;
        }
        self.request_animation_tick(60, cx);
        Some((glyph, frame))
    }

    /// The reveal of new bottom rows at render time: `(shift, extra)` while
    /// it runs (asking for frames), `None` once settled, when the user
    /// scrolled away, or when the window is inactive.
    pub(super) fn history_reveal(&self, cx: &mut Context<Self>) -> Option<(f32, f32)> {
        let list = self.history.scroller.read(cx);
        // (A list with no rows yet has not anchored: not "scrolled away".)
        let scrolled_away = list.item_count() > 0 && !list.is_following_tail();
        if (!self.frame.window_active.get() && !super::motion::held()) || scrolled_away {
            self.frame.motion.cancel_reveal();
            return None;
        }
        let reveal = self.frame.motion.reveal_now(Instant::now())?;
        self.request_animation_tick(60, cx);
        Some(reveal)
    }

    /// Observe `history`'s scroller for the window `window` (`None`: the
    /// main window): each window's list drives its own pill, saved place
    /// and scroll preload.
    pub(super) fn observe_history_scroll(
        history: &super::history_state::HistoryUi,
        window: Option<quill::ids::ChatId>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&history.scroller, move |this, _, cx| {
            this.note_history_scroll(window, cx);
        })
        .detach();
        // The scroller notifies only when it starts or stops following the
        // tail; each scroll in between arrives as `MessageScrolled`. One that
        // notified already ran the observer above.
        cx.subscribe(
            &history.scroller,
            move |this, _, event: &gpui_kit::component::message_scroller::MessageScrolled, cx| {
                if !event.notified {
                    this.note_history_scroll(window, cx);
                }
            },
        )
        .detach();
    }

    /// The history list of the window `window` (`None`: the main window)
    /// scrolled (or its rows moved): refresh its pill. Observed on that
    /// list's scroller, so it puts that window's state in place whatever
    /// state is there; a closed window's list runs nothing.
    fn note_history_scroll(&mut self, window: Option<quill::ids::ChatId>, cx: &mut Context<Self>) {
        self.in_window_scope(window, cx, |this, cx| {
            // A link tooltip belongs to the text under the pointer: the rows
            // moved, and a wheel sends no mouse move to end it.
            this.set_link_tooltip(None, cx);
            // Record where the reader is now: the saved position follows
            // every scroll, not only the next full render.
            if let Some(key) = this.history.anchor.key() {
                this.remember_scroll(key, cx);
            }
            this.preload_history_by_scroll(cx);
            // Pinned to the live edge, rows only move because messages arrive.
            if this.history.scroller.read(cx).is_following_tail() {
                return;
            }
            let now = cx.background_executor().now();
            this.history.scroll_date.scrolled(now, false);
            // The pill lives in the conversation: the chat list can replay.
            this.notify_conversation(cx);
        });
    }

    /// tdesktop `HistoryWidget::preloadHistoryByScroll`: ask for the older
    /// or newer page while three screens are still left toward that end, so
    /// a scroll rarely reaches the edge of the loaded window and waits there.
    fn preload_history_by_scroll(&mut self, cx: &mut Context<Self>) {
        let Some((above, below, viewport)) = self.history.scroller.read(cx).distance_to_edges()
        else {
            return;
        };
        let (older, newer) = preload_due(above, below, viewport);
        if older {
            self.maybe_auto_load_older(cx);
        } else if let Some(live) = self.live.as_mut()
            && let Some(chat_id) = live.driver.session.open_chat_id()
            && let Some(history) = live.driver.session.histories.get_mut(&chat_id.0)
        {
            // Scrolled away from the top edge: a failed older page may be
            // asked for again when the reader comes back to it.
            history.clear_load_failed();
        }
        if newer {
            self.maybe_auto_load_newer(cx);
        }
    }

    /// Resolve the probed top row to its day; a changed day while the pill
    /// is up holds it longer.
    fn refresh_scroll_date_top(&mut self) {
        let Some((ix, separator)) = self.history.scroll_top_probe.get() else {
            return;
        };
        let Some(last) = self.history.rows.len().checked_sub(1) else {
            return;
        };
        let Some(rows) = self.history.rows.get(..=ix.min(last)) else {
            return;
        };
        let label = rows
            .iter()
            .rev()
            .find_map(|row| row.day_label().map(str::to_string));
        if self.history.scroll_date.top_label.is_some()
            && self.history.scroll_date.top_label != label
        {
            self.history.scroll_date.hold_for_day_change();
        }
        self.history.scroll_date.top_label = label;
        self.history.scroll_date.separator_at_top = separator;
    }

    /// The floating pill, absolutely positioned at the top center.
    pub(super) fn scroll_date_pill(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.refresh_scroll_date_top();
        let now = cx.background_executor().now();
        self.history.scroll_date.settle(now);
        let pill = self.floating_date_pill(cx);
        let covered = pill
            .is_some()
            .then(|| self.history.scroll_top_probe.get().map(|(ix, _)| ix))
            .flatten();
        self.history.scroll_date.cover(covered);
        pill
    }

    fn floating_date_pill(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = cx.background_executor().now();
        let motion = self.history.scroll_date.motion(now);
        if motion == DateMotion::Hidden {
            return None;
        }
        let label = self.history.scroll_date.top_label.clone()?;
        if self.history.scroll_date.separator_at_top {
            return None;
        }
        match motion {
            DateMotion::Still { until_fade } => self.wake_date_pill(until_fade, cx),
            _ => self.request_animation_tick(30, cx),
        }
        let alpha = self.history.scroll_date.opacity(now);
        // The wide layout centres it in its column (`PaintDate` with
        // `chatWide`).
        // Under the header pill when one floats over the rows.
        let column = div()
            .absolute()
            .top(self.history_insets().top + px(8.))
            .left_0();
        let column = if self.chat_wide() {
            column.w(px(quill::chat_wide::WIDE_CHAT_WIDTH))
        } else {
            column.right_0()
        };
        Some(
            column
                .flex()
                .justify_center()
                .opacity(alpha)
                .debug_selector(|| "floating-date".to_string())
                .child(super::anim_layer::occluder(
                    // Floats over the history: its click opens the
                    // calendar only, never the media under it.
                    super::conversation::date_pill_button(&label, cx)
                        .block_mouse_except_scroll()
                        .map(|pill| {
                            match super::glass::lens(super::glass::GlassRole::Control, cx) {
                                Some(glass) => pill
                                    .bg(gpui_kit::transparent_black())
                                    .text_color(cx.theme().foreground)
                                    .backdrop_glass(Some(glass)),
                                None => pill,
                            }
                        }),
                ))
                .into_any_element(),
        )
    }

    fn wake_date_pill(&mut self, wait: Duration, cx: &mut Context<Self>) {
        if self.history.scroll_date.wake_armed() {
            return;
        }
        let task = self.spawn_scoped(cx, async move |app, cx| {
            cx.background_executor().timer(wait).await;
            let _ = app.update(cx, |this, cx| {
                this.history.scroll_date.wake_fired();
                this.notify_conversation(cx);
            });
        });
        self.history.scroll_date.arm_wake(task);
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::history_fx::{DateMotion, ScrollDate, jump_fade, jump_fade_active};
    use quill::clock::Instant;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn jump_fade_curve() {
        assert_eq!(jump_fade(ms(0)), 0.);
        let arrive_mid = jump_fade(ms(80));
        assert!(
            arrive_mid > 0.7 && arrive_mid < 1.0,
            "arrive_mid={arrive_mid}"
        );
        assert!((jump_fade(ms(160)) - 1.).abs() < 1e-4);
        assert!((jump_fade(ms(300)) - 1.).abs() < 1e-4);
        let release_mid = jump_fade(ms(950));
        assert!(
            release_mid > 0.0 && release_mid < 0.25,
            "release_mid={release_mid}"
        );
        assert_eq!(jump_fade(ms(1500)), 0.);
        assert_eq!(jump_fade(ms(9000)), 0.);
        assert!(jump_fade_active(ms(1499)));
        assert!(!jump_fade_active(ms(1500)));
    }

    #[test]
    fn date_pill_shows_then_hides_after_idle() {
        let t0 = Instant::now();
        let mut date = ScrollDate::default();
        assert_eq!(date.opacity(t0), 0.);
        date.scrolled(t0, false);
        assert!(date.opacity(t0) < 0.01);
        assert_eq!(date.opacity(t0 + ms(300)), 1.);
        assert_eq!(date.opacity(t0 + ms(700)), 1.);
        assert!(date.opacity(t0 + ms(900)) < 1.);
        assert_eq!(date.opacity(t0 + ms(1000)), 0.);
        // Continued scrolling keeps it up.
        date.scrolled(t0 + ms(800), false);
        assert_eq!(date.opacity(t0 + ms(1500)), 1.);
    }

    #[test]
    fn date_pill_needs_the_clock_only_while_it_fades() {
        let still = |n| DateMotion::Still { until_fade: ms(n) };
        let t0 = Instant::now();
        let mut date = ScrollDate::default();
        assert_eq!(date.motion(t0), DateMotion::Hidden);
        date.scrolled(t0, false);
        assert_eq!(date.motion(t0), DateMotion::Fading);
        assert_eq!(date.motion(t0 + ms(199)), DateMotion::Fading);
        assert_eq!(date.motion(t0 + ms(200)), still(600));
        assert_eq!(date.motion(t0 + ms(799)), still(1));
        assert_eq!(date.motion(t0 + ms(800)), DateMotion::Fading);
        assert_eq!(date.motion(t0 + ms(1000)), DateMotion::Hidden);
        date.scrolled(t0 + ms(900), false);
        assert_eq!(date.motion(t0 + ms(900)), still(800));
    }

    #[test]
    fn a_settled_pill_drops_its_timer_and_its_covered_row() {
        let t0 = Instant::now();
        let mut date = ScrollDate::default();
        date.scrolled(t0, false);
        date.cover(Some(3));
        date.arm_wake(gpui_kit::Task::ready(()));
        assert_eq!(date.covered_row(), Some(3));
        date.settle(t0 + ms(500));
        assert_eq!(date.covered_row(), Some(3), "the hold still runs");
        assert!(date.wake_armed());
        date.settle(t0 + ms(1000));
        assert_eq!(date.covered_row(), None);
        assert!(!date.wake_armed(), "the old timer goes with the old stage");
        date.scrolled(t0 + ms(1100), false);
        assert!(!date.wake_armed(), "the next scroll starts a fresh stage");
    }

    #[test]
    fn day_change_extends_the_timeout() {
        let t0 = Instant::now();
        let mut date = ScrollDate::default();
        date.scrolled(t0, true);
        assert_eq!(date.opacity(t0 + ms(2500)), 1.);
        assert_eq!(date.opacity(t0 + ms(3000)), 0.);
    }
}

#[cfg(test)]
mod fly_tests {
    use crate::ui::history_fx::{REACTION_FLY_DURATION, reaction_fly_frame};
    use std::time::Duration;

    #[test]
    fn reaction_fly_rises_fades_and_ends() {
        let start = reaction_fly_frame(Duration::ZERO, false).unwrap();
        assert!(start.scale < 1. && start.alpha >= 1. - 1e-4 && start.rise == 0.);
        let mid = reaction_fly_frame(Duration::from_millis(200), false).unwrap();
        assert!(mid.scale > 1. && mid.rise > start.rise);
        let late = reaction_fly_frame(Duration::from_millis(500), false).unwrap();
        assert!(late.alpha < mid.alpha);
        assert_eq!(reaction_fly_frame(REACTION_FLY_DURATION, false), None);
    }

    #[test]
    fn reaction_fly_is_skipped_for_reduced_motion() {
        assert_eq!(reaction_fly_frame(Duration::ZERO, true), None);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "history_fx_tests.rs"]
mod ui_tests;
