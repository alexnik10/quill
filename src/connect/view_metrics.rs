//! Connect driver: `sendMessageViewMetrics` wired to the deterministic
//! [`crate::view_metrics::ViewMetricsTracker`]. No detached timers; callers
//! and `poll_ticks` advance the manual clock.
use super::*;
use crate::ids::RequestId;
use crate::state::{NewsfeedPurpose, RequestPurpose};
use crate::telegram::requests::{MessageViewMetrics, send_message_view_metrics};
use crate::view_metrics::VisibleMessage;

impl<S: JsonSender> ConnectDriver<S> {
    /// Sends a single `sendMessageViewMetrics` request.
    pub fn send_message_view_metrics(
        &mut self,
        metrics: &MessageViewMetrics,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if metrics.time_in_view_ms <= 0 {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::SendViewMetrics);
        let extra = self.session.request(purpose, Some(metrics.chat_id));
        let json = send_message_view_metrics(extra, metrics);
        let sent = self.send_json_request(extra, &json)?;
        Ok(Some(sent))
    }

    /// Records user activity for the 15-second active view window.
    pub fn record_view_activity(&mut self, now_ms: u64) {
        self.view_metrics.record_activity(now_ms);
    }

    /// Updates visible messages in the tracker and sends every flushed
    /// `sendMessageViewMetrics`. Returns how many metrics were sent.
    pub fn update_visible_messages(
        &mut self,
        now_ms: u64,
        visible: &[VisibleMessage],
    ) -> Result<usize, ConnectSendError> {
        let flushed = self.view_metrics.update_visible(now_ms, visible);
        self.send_flushed_view_metrics(&flushed)
    }

    /// Flushes all tracked views (viewport destroyed / chat closed) and sends
    /// their metrics. Returns how many metrics were sent.
    pub fn flush_view_metrics(&mut self, now_ms: u64) -> Result<usize, ConnectSendError> {
        let flushed = self.view_metrics.flush_all(now_ms);
        self.send_flushed_view_metrics(&flushed)
    }

    /// Advances the view-metrics clock from the poll loop and sends any due
    /// metrics. Returns `true` when at least one request went out.
    pub fn view_metrics_tick(&mut self, now_ms: u64) -> bool {
        if !self.chats_path_active() {
            return false;
        }
        let flushed = self.view_metrics.tick(now_ms);
        self.send_flushed_view_metrics(&flushed)
            .is_ok_and(|sent| sent > 0)
    }

    fn send_flushed_view_metrics(
        &mut self,
        flushed: &[MessageViewMetrics],
    ) -> Result<usize, ConnectSendError> {
        if flushed.is_empty() {
            return Ok(0);
        }
        if !self.chats_path_active() {
            return Ok(0);
        }
        let mut sent = 0;
        for metrics in flushed {
            if self.send_message_view_metrics(metrics)?.is_some() {
                sent += 1;
            }
        }
        Ok(sent)
    }
}
