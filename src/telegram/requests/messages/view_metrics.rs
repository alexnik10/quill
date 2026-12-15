//! `MessageSource` and `sendMessageViewMetrics` (TDLib 1.8.72).
use crate::ids::{ChatId, MessageId, RequestId};
use crate::telegram::envelope::NewsfeedRecommendation;
use crate::telegram::requests::newsfeed::recommendation_value;
use serde_json::{Value, json};

/// `MessageSource`: where a message was seen or acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageSource {
    ChatHistory,
    MessageThreadHistory,
    ForumTopicHistory,
    DirectMessagesChatTopicHistory,
    HistoryPreview,
    ChatList,
    Search,
    ChatEventLog,
    Notification,
    Screenshot,
    /// The newsfeed, recommended messages included.
    Newsfeed,
    /// A story, e.g. a message reposted to one.
    Story,
    Other,
}

impl MessageSource {
    /// The `MessageSource` constructor.
    pub fn type_name(self) -> &'static str {
        match self {
            Self::ChatHistory => "messageSourceChatHistory",
            Self::MessageThreadHistory => "messageSourceMessageThreadHistory",
            Self::ForumTopicHistory => "messageSourceForumTopicHistory",
            Self::DirectMessagesChatTopicHistory => "messageSourceDirectMessagesChatTopicHistory",
            Self::HistoryPreview => "messageSourceHistoryPreview",
            Self::ChatList => "messageSourceChatList",
            Self::Search => "messageSourceSearch",
            Self::ChatEventLog => "messageSourceChatEventLog",
            Self::Notification => "messageSourceNotification",
            Self::Screenshot => "messageSourceScreenshot",
            Self::Newsfeed => "messageSourceNewsfeed",
            Self::Story => "messageSourceStory",
            Self::Other => "messageSourceOther",
        }
    }

    /// The `source` field: the object, or null when unknown.
    pub(crate) fn value(source: Option<Self>) -> Value {
        source.map_or(Value::Null, |source| json!({ "@type": source.type_name() }))
    }
}

/// What one `sendMessageViewMetrics` reports about one message view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageViewMetrics {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    /// Seen by at least one pixel.
    pub time_in_view_ms: i32,
    /// Seen within 15 seconds after any action of the person.
    pub active_time_in_view_ms: i32,
    /// Full message height to viewport height, in 1/1000; 0 when unknown.
    pub height_to_viewport_ratio_per_mille: i32,
    /// Viewed height to full message height, in 1/1000 (0-1000); 0 when
    /// unknown.
    pub seen_range_ratio_per_mille: i32,
    pub source: Option<MessageSource>,
    pub recommendation: Option<NewsfeedRecommendation>,
}

/// `sendMessageViewMetrics chat_id:int53 message_id:int53
/// time_in_view_ms:int32 active_time_in_view_ms:int32
/// height_to_viewport_ratio_per_mille:int32 seen_range_ratio_per_mille:int32
/// source:MessageSource recommendation:newsfeedRecommendation = Ok;`
pub fn send_message_view_metrics(extra: RequestId, metrics: &MessageViewMetrics) -> String {
    json!({
        "@type": "sendMessageViewMetrics",
        "@extra": extra.as_extra(),
        "chat_id": metrics.chat_id.0,
        "message_id": metrics.message_id.0,
        "time_in_view_ms": metrics.time_in_view_ms.max(0),
        "active_time_in_view_ms": metrics.active_time_in_view_ms.max(0),
        "height_to_viewport_ratio_per_mille": metrics.height_to_viewport_ratio_per_mille.max(0),
        "seen_range_ratio_per_mille": metrics.seen_range_ratio_per_mille.clamp(0, 1000),
        "source": MessageSource::value(metrics.source),
        "recommendation": recommendation_value(metrics.recommendation.as_ref()),
    })
    .to_string()
}
