//! Request purposes for global and in-chat search, top chats and date jumps.
use crate::state::request_purpose::flat_purposes;

/// In-flight requests for global and in-chat search, top chats and date jumps; wrapped as
/// [`RequestPurpose::Search`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchPurpose {
    SearchChats,
    SearchMessages,
    SearchRecentlyFoundChats,
    /// Phase 7.2: `searchPublicChats` — public username/title lookup across
    /// all public chats (not just known ones). Sent alongside `searchChats`.
    SearchPublicChats,
    AddRecentlyFoundChat,
    /// `searchChatsOnServer`: the server's title/username hits, merged
    /// behind `SearchChats` (never gates the search status).
    SearchChatsOnServer,
    /// `searchPublicPosts` (the "Public posts" scope of a plain query).
    SearchPublicPosts,
    /// `searchPublicMessagesByTag` (the "Public posts" scope of a hashtag).
    SearchPublicMessagesByTag,
    /// The next page of the open global search (`searchMessages` or
    /// `searchPublicMessagesByTag` with the saved `next_offset`; appended to
    /// the hits; matched by its request id to the page the search waits
    /// for).
    SearchMessagesMore,
    /// The next page of `searchPublicPosts`.
    SearchPublicPostsMore,
    /// `getRecommendedChats`: the Channels tab's recommendations.
    GetRecommendedChats,
    /// `getPublicPostSearchLimits`: the free searches left for the Posts tab.
    GetPublicPostSearchLimits,
    /// `getTopChats(topChatCategoryUsers)`: the "Frequent contacts" strip.
    GetTopChats,
    /// `removeTopChat`; response is `ok`, the entry left the strip
    /// optimistically.
    RemoveTopChat,
    /// `removeRecentlyFoundChat`; response is `ok`, the row left the Recent
    /// list optimistically.
    RemoveRecentlyFoundChat,
    /// `setOption(disable_top_chats)`; the truth arrives as `updateOption`.
    SetTopChatsDisabled,
    SearchChatMessages,
    /// `searchSecretMessages`: non-empty query search inside a secret chat
    /// (schema 1.8.67, line 13660). Response is `foundMessages`.
    SearchSecretMessages,
    /// The next older page of the open in-chat search (appended to the
    /// hits; matched by its request id to the page the search waits for).
    SearchChatMessagesMore,
    /// Next page of an in-chat `searchSecretMessages` query using
    /// `foundMessages.next_offset`.
    SearchSecretMessagesMore,
    /// `searchChatMembers` behind the in-chat "From:" picker.
    SearchFromMembers,
    /// `getChatMessageByDate` of a jump to date.
    GetChatMessageByDate,
    /// `getChatMessageCalendar` page of the calendar box (the box waits
    /// for the `RequestId` of its page).
    GetChatMessageCalendar,
    /// `viewSponsoredChat`. Response is `ok`.
    ViewSponsoredChat,
}

flat_purposes!(Search(SearchPurpose) {
    SearchChats,
    SearchMessages,
    SearchRecentlyFoundChats,
    SearchPublicChats,
    AddRecentlyFoundChat,
    SearchChatsOnServer,
    SearchPublicPosts,
    SearchPublicMessagesByTag,
    SearchMessagesMore,
    SearchPublicPostsMore,
    GetRecommendedChats,
    GetPublicPostSearchLimits,
    GetTopChats,
    RemoveTopChat,
    RemoveRecentlyFoundChat,
    SetTopChatsDisabled,
    SearchChatMessages,
    SearchSecretMessages,
    SearchChatMessagesMore,
    SearchSecretMessagesMore,
    SearchFromMembers,
    GetChatMessageByDate,
    ViewSponsoredChat,
});
