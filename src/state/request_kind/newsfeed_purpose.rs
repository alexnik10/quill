//! Classifies the Newsfeed requests.
use super::RequestKind;
use crate::state::NewsfeedPurpose;

impl NewsfeedPurpose {
    /// What this request is. Exhaustive: a new variant must be classified here.
    pub(crate) fn kind(&self) -> RequestKind {
        match self {
            Self::GetFeed { .. }
            | Self::Read { .. }
            | Self::GetRecommended { .. }
            | Self::SearchRecommended
            | Self::GetInterestCategories
            | Self::SendEvent
            | Self::GetSponsored { .. }
            | Self::ViewSponsored { .. }
            | Self::ClickSponsored { .. }
            | Self::SendViewMetrics => RequestKind::Lookup,
            Self::SetInterestCategories
            | Self::SetMessageInterest { .. }
            | Self::ReportSponsored { .. }
            | Self::ToggleHiddenFromChatLists { .. } => RequestKind::UserAction,
        }
    }
}
