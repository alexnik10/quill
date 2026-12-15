//! Refused (or lost) Newsfeed requests: each leaves the stage that holds it.
use crate::state::*;

impl Session {
    pub(crate) fn apply_newsfeed_error(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        let Some(pending) = pending else {
            return;
        };
        let RequestPurpose::Newsfeed(purpose) = pending.purpose else {
            return;
        };
        let asked = pending.id;
        let reason = error_reason(err);
        let newsfeed = &mut self.newsfeed;
        match purpose {
            NewsfeedPurpose::GetFeed { chat_folder_id, .. } => {
                if let Some(feed) = newsfeed.feeds.get_mut(&chat_folder_id) {
                    feed.page.failed(Some(asked), reason, false);
                }
            }
            NewsfeedPurpose::GetRecommended { .. } => {
                newsfeed.recommended.failed(Some(asked), reason, false);
            }
            NewsfeedPurpose::SearchRecommended => {
                if let RecommendedSearch::Loading { query, request } = &mut newsfeed.search
                    && *request == asked
                {
                    let query = std::mem::take(query);
                    newsfeed.search = RecommendedSearch::Failed {
                        query,
                        error: reason,
                    };
                }
            }
            NewsfeedPurpose::GetInterestCategories => {
                newsfeed.interests.failed(Some(asked), reason, false);
            }
            NewsfeedPurpose::SetInterestCategories => {
                if matches!(newsfeed.interest_save, InterestSave::Saving { request, .. } if request == asked)
                {
                    newsfeed.interest_save = InterestSave::Failed(reason);
                }
            }
            NewsfeedPurpose::GetSponsored {
                for_recommendations,
            } => {
                let slot = newsfeed.sponsored_mut(for_recommendations);
                if *slot == (NewsfeedSponsored::Loading { request: asked }) {
                    *slot = NewsfeedSponsored::Failed(reason);
                }
            }
            NewsfeedPurpose::ViewSponsored { message_id } => {
                // Not counted: the next show reports it again.
                newsfeed.viewed_ads.remove(&message_id);
            }
            NewsfeedPurpose::ReportSponsored { message_id } => {
                if let Some(report) = newsfeed.reports.get_mut(&message_id) {
                    report.failed(Some(asked), reason, false);
                }
            }
            NewsfeedPurpose::ToggleHiddenFromChatLists { chat_id, is_hidden } => {
                newsfeed
                    .outcomes
                    .push_back(NewsfeedOutcome::HiddenToggleFailed {
                        chat_id,
                        is_hidden,
                        reason,
                    });
            }
            // Held in `reads` / `message_interest` until settled; nothing
            // else waits.
            NewsfeedPurpose::Read { .. }
            | NewsfeedPurpose::SetMessageInterest { .. }
            | NewsfeedPurpose::SendEvent
            | NewsfeedPurpose::ClickSponsored { .. }
            | NewsfeedPurpose::SendViewMetrics => {}
        }
    }
}
