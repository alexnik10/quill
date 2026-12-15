//! Deterministic, manual-clock message view metrics tracker for TDLib 1.8.72's
//! `sendMessageViewMetrics`.
//!
//! TDLib specifies that `sendMessageViewMetrics` must be called when:
//! - a message has not been seen for more than 300 ms ([`UNSEEN_FLUSH_MS`]),
//! - the viewport is destroyed ([`ViewMetricsTracker::flush_all`]), or
//! - the total view duration exceeds 5 minutes ([`MAX_VIEW_DURATION_MS`]).
//!
//! Active time counts visibility within 15 seconds ([`ACTIVE_WINDOW_MS`]) of
//! any user action recorded via [`ViewMetricsTracker::record_activity`].
//!
//! This module owns no timers or wall clocks: every method takes `now_ms: u64`
//! so the driver's poll loop and unit tests drive it deterministically.
use crate::ids::{ChatId, ChatMessage, MessageId};
use crate::telegram::envelope::NewsfeedRecommendation;
use crate::telegram::requests::{MessageSource, MessageViewMetrics};
use std::collections::{BTreeMap, HashSet};

/// TDLib: flush when a message has not been seen for more than 300 ms.
pub const UNSEEN_FLUSH_MS: u64 = 300;
/// TDLib: flush when a single view exceeds 5 minutes (300,000 ms).
pub const MAX_VIEW_DURATION_MS: u64 = 5 * 60 * 1000;
/// TDLib: active time is visibility within 15 seconds after any user action.
pub const ACTIVE_WINDOW_MS: u64 = 15_000;

/// One message currently visible by at least 1 pixel in a viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleMessage {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    /// Ratio of full message height to viewport height in 1/1000 fractions;
    /// 0 if unknown.
    pub height_to_viewport_ratio_per_mille: i32,
    /// Top of the currently visible slice of the message in 0..=1000.
    pub seen_top_per_mille: i32,
    /// Bottom of the currently visible slice of the message in 0..=1000.
    pub seen_bottom_per_mille: i32,
    pub source: Option<MessageSource>,
    pub recommendation: Option<NewsfeedRecommendation>,
}

impl VisibleMessage {
    /// Computes per-mille height and seen-range ratios from viewport-relative
    /// coordinates (`0.0..=viewport_height` is visible). Returns `None` if the
    /// message has zero overlap with the viewport or non-positive heights.
    pub fn from_geometry(
        chat_id: ChatId,
        message_id: MessageId,
        message_top_px: f32,
        message_height_px: f32,
        viewport_height_px: f32,
        source: Option<MessageSource>,
        recommendation: Option<NewsfeedRecommendation>,
    ) -> Option<Self> {
        if !(message_height_px.is_finite()
            && viewport_height_px.is_finite()
            && message_top_px.is_finite())
            || message_height_px <= 0.0
            || viewport_height_px <= 0.0
        {
            return None;
        }
        let message_bottom_px = message_top_px + message_height_px;
        let vis_top = message_top_px.max(0.0);
        let vis_bottom = message_bottom_px.min(viewport_height_px);
        if vis_bottom <= vis_top {
            return None;
        }
        let height_ratio = ((message_height_px / viewport_height_px) * 1000.0).round();
        let height_to_viewport_ratio_per_mille = if height_ratio.is_finite() {
            (height_ratio as i64).clamp(0, i32::MAX as i64) as i32
        } else {
            0
        };
        let top_pm = (((vis_top - message_top_px) / message_height_px) * 1000.0)
            .round()
            .clamp(0.0, 1000.0) as i32;
        let bottom_pm = (((vis_bottom - message_top_px) / message_height_px) * 1000.0)
            .round()
            .clamp(0.0, 1000.0) as i32;
        Some(Self {
            chat_id,
            message_id,
            height_to_viewport_ratio_per_mille,
            seen_top_per_mille: top_pm,
            seen_bottom_per_mille: bottom_pm,
            source,
            recommendation,
        })
    }

    fn key(&self) -> ChatMessage {
        ChatMessage::new(self.chat_id, self.message_id)
    }
}

/// Explicit visibility stage of one tracked message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visibility {
    Visible { last_sample_ms: u64 },
    Hidden { since_ms: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrackedView {
    visibility: Visibility,
    time_in_view_ms: u64,
    active_time_in_view_ms: u64,
    height_to_viewport_ratio_per_mille: i32,
    /// Covered vertical span in 0..=1000; `None` when full height is unknown.
    seen_range: Option<(i32, i32)>,
    source: Option<MessageSource>,
    recommendation: Option<NewsfeedRecommendation>,
}

impl TrackedView {
    fn new(sample: &VisibleMessage, now_ms: u64) -> Self {
        Self {
            visibility: Visibility::Visible {
                last_sample_ms: now_ms,
            },
            time_in_view_ms: 0,
            active_time_in_view_ms: 0,
            height_to_viewport_ratio_per_mille: sample.height_to_viewport_ratio_per_mille.max(0),
            seen_range: normalized_span(sample.seen_top_per_mille, sample.seen_bottom_per_mille),
            source: sample.source,
            recommendation: sample.recommendation,
        }
    }

    fn accumulate(&mut self, now_ms: u64, last_activity_ms: Option<u64>) {
        let Visibility::Visible { last_sample_ms } = self.visibility else {
            return;
        };
        if now_ms <= last_sample_ms {
            return;
        }
        let dt = now_ms - last_sample_ms;
        self.time_in_view_ms = self.time_in_view_ms.saturating_add(dt);
        if let Some(act_ms) = last_activity_ms {
            let active_end = act_ms.saturating_add(ACTIVE_WINDOW_MS);
            let overlap_start = last_sample_ms.max(act_ms);
            let overlap_end = now_ms.min(active_end);
            if overlap_end > overlap_start {
                self.active_time_in_view_ms = self
                    .active_time_in_view_ms
                    .saturating_add(overlap_end - overlap_start);
            }
        }
        self.visibility = Visibility::Visible {
            last_sample_ms: now_ms,
        };
    }

    fn merge_sample(&mut self, sample: &VisibleMessage, now_ms: u64) {
        if sample.height_to_viewport_ratio_per_mille > 0 {
            self.height_to_viewport_ratio_per_mille = self
                .height_to_viewport_ratio_per_mille
                .max(sample.height_to_viewport_ratio_per_mille);
        }
        if let Some((top, bottom)) =
            normalized_span(sample.seen_top_per_mille, sample.seen_bottom_per_mille)
        {
            self.seen_range = Some(match self.seen_range {
                Some((prev_top, prev_bottom)) => (prev_top.min(top), prev_bottom.max(bottom)),
                None => (top, bottom),
            });
        }
        if sample.source.is_some() {
            self.source = sample.source;
        }
        if sample.recommendation.is_some() {
            self.recommendation = sample.recommendation;
        }
        self.visibility = Visibility::Visible {
            last_sample_ms: now_ms,
        };
    }

    fn to_metrics(self, key: ChatMessage) -> Option<MessageViewMetrics> {
        if self.time_in_view_ms == 0 {
            return None;
        }
        let seen_range_ratio_per_mille = self
            .seen_range
            .map_or(0, |(top, bottom)| (bottom - top).clamp(0, 1000));
        let time_ms = self.time_in_view_ms.min(i32::MAX as u64) as i32;
        let active_ms = self
            .active_time_in_view_ms
            .min(self.time_in_view_ms)
            .min(i32::MAX as u64) as i32;
        Some(MessageViewMetrics {
            chat_id: key.chat,
            message_id: key.message,
            time_in_view_ms: time_ms,
            active_time_in_view_ms: active_ms,
            height_to_viewport_ratio_per_mille: self.height_to_viewport_ratio_per_mille.max(0),
            seen_range_ratio_per_mille,
            source: self.source,
            recommendation: self.recommendation,
        })
    }

    fn reset_window(&mut self, now_ms: u64) {
        self.time_in_view_ms = 0;
        self.active_time_in_view_ms = 0;
        self.visibility = Visibility::Visible {
            last_sample_ms: now_ms,
        };
    }
}

fn normalized_span(top: i32, bottom: i32) -> Option<(i32, i32)> {
    let top = top.clamp(0, 1000);
    let bottom = bottom.clamp(0, 1000);
    (bottom > top).then_some((top, bottom))
}

/// Tracks visible messages and emits [`MessageViewMetrics`] when TDLib's flush
/// conditions trigger. Uses a `BTreeMap` so flush order is deterministic.
#[derive(Debug, Default)]
pub struct ViewMetricsTracker {
    tracked: BTreeMap<(i64, i64), TrackedView>,
    last_activity_ms: Option<u64>,
}

impl ViewMetricsTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a user action (scroll, click, keypress, focus) at `now_ms`.
    pub fn record_activity(&mut self, now_ms: u64) {
        self.last_activity_ms = Some(
            self.last_activity_ms
                .map_or(now_ms, |prev| prev.max(now_ms)),
        );
    }

    /// Number of currently tracked messages (visible or within the 300 ms
    /// grace period).
    pub fn tracked_count(&self) -> usize {
        self.tracked.len()
    }

    /// Updates the set of currently visible messages at `now_ms` and returns
    /// any metrics that must be flushed now.
    pub fn update_visible(
        &mut self,
        now_ms: u64,
        visible: &[VisibleMessage],
    ) -> Vec<MessageViewMetrics> {
        for view in self.tracked.values_mut() {
            view.accumulate(now_ms, self.last_activity_ms);
        }

        let mut seen_now = HashSet::with_capacity(visible.len());
        for sample in visible {
            let key = sample.key();
            let map_key = (key.chat.0, key.message.0);
            seen_now.insert(map_key);
            match self.tracked.get_mut(&map_key) {
                Some(entry) => entry.merge_sample(sample, now_ms),
                None => {
                    self.tracked
                        .insert(map_key, TrackedView::new(sample, now_ms));
                }
            }
        }

        for (map_key, view) in &mut self.tracked {
            if !seen_now.contains(map_key) && matches!(view.visibility, Visibility::Visible { .. })
            {
                view.visibility = Visibility::Hidden { since_ms: now_ms };
            }
        }

        self.collect_due(now_ms)
    }

    /// Advances the manual clock to `now_ms` without changing which messages
    /// are visible, returning any metrics that crossed the 300 ms unseen grace
    /// or 5-minute max duration.
    pub fn tick(&mut self, now_ms: u64) -> Vec<MessageViewMetrics> {
        for view in self.tracked.values_mut() {
            view.accumulate(now_ms, self.last_activity_ms);
        }
        self.collect_due(now_ms)
    }

    /// Flushes every tracked message immediately (e.g. viewport destroyed,
    /// chat closed, or account switched).
    pub fn flush_all(&mut self, now_ms: u64) -> Vec<MessageViewMetrics> {
        let mut flushed = Vec::new();
        let tracked = std::mem::take(&mut self.tracked);
        for ((chat_id, message_id), mut view) in tracked {
            view.accumulate(now_ms, self.last_activity_ms);
            let key = ChatMessage::new(ChatId(chat_id), MessageId(message_id));
            if let Some(metrics) = view.to_metrics(key) {
                flushed.push(metrics);
            }
        }
        flushed
    }

    /// Discards all tracked views without emitting (e.g. sign-out).
    pub fn clear(&mut self) {
        self.tracked.clear();
        self.last_activity_ms = None;
    }

    fn collect_due(&mut self, now_ms: u64) -> Vec<MessageViewMetrics> {
        let mut flushed = Vec::new();
        let mut remove = Vec::new();

        for (&(chat_id, message_id), view) in &mut self.tracked {
            let key = ChatMessage::new(ChatId(chat_id), MessageId(message_id));
            match view.visibility {
                Visibility::Hidden { since_ms } => {
                    if now_ms.saturating_sub(since_ms) > UNSEEN_FLUSH_MS {
                        if let Some(metrics) = view.to_metrics(key) {
                            flushed.push(metrics);
                        }
                        remove.push((chat_id, message_id));
                    }
                }
                Visibility::Visible { .. } => {
                    if view.time_in_view_ms > MAX_VIEW_DURATION_MS {
                        if let Some(metrics) = view.to_metrics(key) {
                            flushed.push(metrics);
                        }
                        view.reset_window(now_ms);
                    }
                }
            }
        }

        for key in remove {
            self.tracked.remove(&key);
        }
        flushed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::RequestId;
    use crate::telegram::requests::send_message_view_metrics;
    use serde_json::Value;

    fn vis(
        chat_id: i64,
        message_id: i64,
        height_pm: i32,
        top_pm: i32,
        bottom_pm: i32,
    ) -> VisibleMessage {
        VisibleMessage {
            chat_id: ChatId(chat_id),
            message_id: MessageId(message_id),
            height_to_viewport_ratio_per_mille: height_pm,
            seen_top_per_mille: top_pm,
            seen_bottom_per_mille: bottom_pm,
            source: Some(MessageSource::Newsfeed),
            recommendation: Some(NewsfeedRecommendation {
                recommendation_id: 55,
                rank: 2,
            }),
        }
    }

    #[test]
    fn from_geometry_clips_and_rejects_invalid() {
        // Fully visible 200px message in 800px viewport.
        let full = VisibleMessage::from_geometry(
            ChatId(-1001),
            MessageId(1),
            100.0,
            200.0,
            800.0,
            Some(MessageSource::ChatHistory),
            None,
        )
        .unwrap();
        assert_eq!(full.height_to_viewport_ratio_per_mille, 250);
        assert_eq!(full.seen_top_per_mille, 0);
        assert_eq!(full.seen_bottom_per_mille, 1000);

        // Top half scrolled off above viewport.
        let partial = VisibleMessage::from_geometry(
            ChatId(-1001),
            MessageId(2),
            -200.0,
            400.0,
            800.0,
            Some(MessageSource::Newsfeed),
            None,
        )
        .unwrap();
        assert_eq!(partial.height_to_viewport_ratio_per_mille, 500);
        assert_eq!(partial.seen_top_per_mille, 500);
        assert_eq!(partial.seen_bottom_per_mille, 1000);

        // Off-screen or invalid heights return None.
        assert!(
            VisibleMessage::from_geometry(ChatId(1), MessageId(1), 800.0, 100.0, 800.0, None, None)
                .is_none()
        );
        assert!(
            VisibleMessage::from_geometry(ChatId(1), MessageId(1), 0.0, 0.0, 800.0, None, None)
                .is_none()
        );
        assert!(
            VisibleMessage::from_geometry(
                ChatId(1),
                MessageId(1),
                f32::NAN,
                100.0,
                800.0,
                None,
                None
            )
            .is_none()
        );
    }

    #[test]
    fn unseen_grace_300ms_and_reappear_preserves_accumulated_view() {
        let mut tracker = ViewMetricsTracker::new();
        tracker.record_activity(1_000);

        assert!(
            tracker
                .update_visible(1_000, &[vis(-1001, 10, 500, 0, 500)])
                .is_empty()
        );
        // Visible for 500ms, then hidden at 1_500.
        assert!(tracker.update_visible(1_500, &[]).is_empty());
        // Still within 300ms grace at 1_800 (1_800 - 1_500 == 300, not > 300).
        assert!(tracker.tick(1_800).is_empty());
        // Reappears at 1_800 showing bottom half -> merges span to 0..=1000.
        assert!(
            tracker
                .update_visible(1_800, &[vis(-1001, 10, 500, 400, 1000)])
                .is_empty()
        );
        // Visible another 400ms, then hidden at 2_200.
        assert!(tracker.update_visible(2_200, &[]).is_empty());
        // Exceeds 300ms unseen grace at 2_501 -> flushes!
        let flushed = tracker.tick(2_501);
        assert_eq!(flushed.len(), 1);
        let m = flushed[0];
        assert_eq!(m.chat_id, ChatId(-1001));
        assert_eq!(m.message_id, MessageId(10));
        assert_eq!(m.time_in_view_ms, 900);
        assert_eq!(m.active_time_in_view_ms, 900);
        assert_eq!(m.height_to_viewport_ratio_per_mille, 500);
        assert_eq!(m.seen_range_ratio_per_mille, 1000);
        assert_eq!(m.source, Some(MessageSource::Newsfeed));
        assert_eq!(tracker.tracked_count(), 0);
    }

    #[test]
    fn active_window_15s_splits_active_and_idle_time() {
        let mut tracker = ViewMetricsTracker::new();
        tracker.record_activity(0);
        assert!(
            tracker
                .update_visible(0, &[vis(-1001, 20, 400, 0, 1000)])
                .is_empty()
        );
        // Advance to 25_000ms without further activity: first 15_000ms active, next 10_000ms idle.
        let flushed = tracker.flush_all(25_000);
        assert_eq!(flushed.len(), 1);
        assert_eq!(flushed[0].time_in_view_ms, 25_000);
        assert_eq!(flushed[0].active_time_in_view_ms, 15_000);
    }

    #[test]
    fn max_duration_5_minutes_flushes_and_continues_tracking() {
        let mut tracker = ViewMetricsTracker::new();
        tracker.record_activity(0);
        assert!(
            tracker
                .update_visible(0, &[vis(-1001, 30, 300, 0, 1000)])
                .is_empty()
        );
        // Exactly 5 minutes: not exceeded yet.
        assert!(tracker.tick(MAX_VIEW_DURATION_MS).is_empty());
        // Exceeds 5 minutes by 1ms: flushes and resets window while staying visible.
        let flushed = tracker.tick(MAX_VIEW_DURATION_MS + 1);
        assert_eq!(flushed.len(), 1);
        assert_eq!(
            flushed[0].time_in_view_ms,
            (MAX_VIEW_DURATION_MS + 1) as i32
        );
        assert_eq!(flushed[0].active_time_in_view_ms, ACTIVE_WINDOW_MS as i32);
        assert_eq!(tracker.tracked_count(), 1);

        // Subsequent flush reports only the new window.
        let next = tracker.flush_all(MAX_VIEW_DURATION_MS + 1_001);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].time_in_view_ms, 1_000);
        assert_eq!(next[0].active_time_in_view_ms, 0);
    }

    #[test]
    fn clear_drops_without_emitting_and_request_builder_clamps() {
        let mut tracker = ViewMetricsTracker::new();
        tracker.update_visible(0, &[vis(-1001, 40, 200, 0, 1000)]);
        assert_eq!(tracker.tracked_count(), 1);
        tracker.clear();
        assert_eq!(tracker.tracked_count(), 0);
        assert!(tracker.flush_all(10_000).is_empty());

        let json = send_message_view_metrics(
            RequestId(77),
            &MessageViewMetrics {
                chat_id: ChatId(-1001),
                message_id: MessageId(40),
                time_in_view_ms: -10,
                active_time_in_view_ms: -5,
                height_to_viewport_ratio_per_mille: -1,
                seen_range_ratio_per_mille: 1500,
                source: Some(MessageSource::Story),
                recommendation: None,
            },
        );
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["@type"], "sendMessageViewMetrics");
        assert_eq!(v["time_in_view_ms"], 0);
        assert_eq!(v["active_time_in_view_ms"], 0);
        assert_eq!(v["height_to_viewport_ratio_per_mille"], 0);
        assert_eq!(v["seen_range_ratio_per_mille"], 1000);
        assert_eq!(v["source"]["@type"], "messageSourceStory");
        assert!(v["recommendation"].is_null());
    }
}
