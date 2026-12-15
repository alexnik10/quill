//! Request purposes for the TDLib 1.8.72 Newsfeed methods.

/// Which page of a chronological feed a `getNewsfeed` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedPage {
    /// From the newest message: the list is replaced.
    Newest,
    /// Around the last read message: the list is replaced.
    FromRead,
    /// Older than the oldest message held.
    Older,
    /// Newer than the newest message held.
    Newer,
}

/// In-flight Newsfeed requests; wrapped as [`RequestPurpose::Newsfeed`].
/// Every answer is matched to the stage that holds its `RequestId`; the
/// fields name what was asked so the error lands on the same stage.
///
/// [`RequestPurpose::Newsfeed`]: crate::state::RequestPurpose::Newsfeed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsfeedPurpose {
    /// `getNewsfeed`; answers `messages`.
    GetFeed { chat_folder_id: i32, page: FeedPage },
    /// `readNewsfeed`; answers `ok`, the new position arrives with
    /// `updateNewsfeedReadPosition`.
    Read { chat_folder_id: i32 },
    /// `getRecommendedNewsfeed`; `append` adds a list after the ones held,
    /// else the lists are replaced.
    GetRecommended { refresh: bool, append: bool },
    /// `searchRecommendedNewsfeed`; the query rides in
    /// `RecommendedSearch::Loading`.
    SearchRecommended,
    /// `getNewsfeedInterestCategories`.
    GetInterestCategories,
    /// `setNewsfeedInterestCategories`; the ids ride in
    /// `InterestSave::Saving`.
    SetInterestCategories,
    /// `setNewsfeedMessageInterest`.
    SetMessageInterest {
        chat_id: i64,
        message_id: i64,
        is_interesting: bool,
    },
    /// `sendNewsfeedEvent`; nothing waits for it.
    SendEvent,
    /// `getNewsfeedSponsoredMessages`.
    GetSponsored { for_recommendations: bool },
    /// `viewNewsfeedSponsoredMessage`.
    ViewSponsored { message_id: i64 },
    /// `clickNewsfeedSponsoredMessage`.
    ClickSponsored { message_id: i64 },
    /// `reportNewsfeedSponsoredMessage`; answers `ReportSponsoredResult`.
    ReportSponsored { message_id: i64 },
    /// `toggleChatIsHiddenFromChatLists`; answers `ChatJoinResult`.
    ToggleHiddenFromChatLists { chat_id: i64, is_hidden: bool },
    /// `sendMessageViewMetrics`; nothing waits for it.
    SendViewMetrics,
}
