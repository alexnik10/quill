//! Builders for the TDLib 1.8.72 Newsfeed methods and
//! `toggleChatIsHiddenFromChatLists` (`schema/td_api.tl`, the block after
//! `getChatHistory`, the sponsored block and the block after `leaveChat`).
use super::MessageSource;
use crate::ids::RequestId;
use crate::telegram::envelope::{NewsfeedPosition, NewsfeedRecommendation};
use serde_json::{Value, json};

/// The largest `getNewsfeed` page (`limit` "can't be greater than 100").
pub const NEWSFEED_PAGE_MAX: i32 = 100;
/// The largest recommended list (`limit` 1-200).
pub const RECOMMENDED_NEWSFEED_MAX: i32 = 200;

/// The file kinds `newsfeedActionOpenMedia` accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NewsfeedMediaType {
    Animation,
    Audio,
    Document,
    Photo,
    Video,
    VideoNote,
    VoiceNote,
}

impl NewsfeedMediaType {
    /// The `FileType` constructor.
    pub fn type_name(self) -> &'static str {
        match self {
            Self::Animation => "fileTypeAnimation",
            Self::Audio => "fileTypeAudio",
            Self::Document => "fileTypeDocument",
            Self::Photo => "fileTypePhoto",
            Self::Video => "fileTypeVideo",
            Self::VideoNote => "fileTypeVideoNote",
            Self::VoiceNote => "fileTypeVoiceNote",
        }
    }
}

/// `NewsfeedAction`: what the person did with a feed message or chat that
/// the server cannot see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NewsfeedAction {
    ShareMessage,
    CopyMessageLink,
    /// `is_in_app`: opened in the in-app browser, not an external one.
    OpenLink {
        is_in_app: bool,
    },
    OpenMedia {
        file_type: NewsfeedMediaType,
    },
    HideChat,
    OpenChat,
    OpenMessage,
    OpenInstantView,
}

impl NewsfeedAction {
    fn value(self) -> Value {
        match self {
            Self::ShareMessage => json!({ "@type": "newsfeedActionShareMessage" }),
            Self::CopyMessageLink => json!({ "@type": "newsfeedActionCopyMessageLink" }),
            Self::OpenLink { is_in_app } => json!({
                "@type": "newsfeedActionOpenLink",
                "is_in_app": is_in_app,
            }),
            Self::OpenMedia { file_type } => json!({
                "@type": "newsfeedActionOpenMedia",
                "file_type": { "@type": file_type.type_name() },
            }),
            Self::HideChat => json!({ "@type": "newsfeedActionHideChat" }),
            Self::OpenChat => json!({ "@type": "newsfeedActionOpenChat" }),
            Self::OpenMessage => json!({ "@type": "newsfeedActionOpenMessage" }),
            Self::OpenInstantView => json!({ "@type": "newsfeedActionOpenInstantView" }),
        }
    }
}

/// `newsfeedPosition` input; `None` is null.
fn position_value(position: Option<&NewsfeedPosition>) -> Value {
    position.map_or(Value::Null, |position| {
        json!({
            "@type": "newsfeedPosition",
            "date": position.date,
            "chat_id": position.chat_id,
            "message_id": position.message_id,
        })
    })
}

/// `newsfeedRecommendation` input; `None` is null. `recommendation_id` is
/// an int64, sent as a string.
pub(crate) fn recommendation_value(recommendation: Option<&NewsfeedRecommendation>) -> Value {
    recommendation.map_or(Value::Null, |recommendation| {
        json!({
            "@type": "newsfeedRecommendation",
            "recommendation_id": recommendation.recommendation_id.to_string(),
            "rank": recommendation.rank,
        })
    })
}

/// `getNewsfeed chat_folder_id:int32 from_position:newsfeedPosition
/// from_read_position:Bool offset:int32 limit:int32 = Messages;`
pub fn get_newsfeed(
    extra: RequestId,
    chat_folder_id: i32,
    from_position: Option<&NewsfeedPosition>,
    from_read_position: bool,
    offset: i32,
    limit: i32,
) -> String {
    json!({
        "@type": "getNewsfeed",
        "@extra": extra.as_extra(),
        "chat_folder_id": chat_folder_id,
        "from_position": position_value(from_position),
        "from_read_position": from_read_position,
        "offset": offset,
        "limit": limit,
    })
    .to_string()
}

/// `readNewsfeed chat_folder_id:int32 position:newsfeedPosition = Ok;`
pub fn read_newsfeed(extra: RequestId, chat_folder_id: i32, position: &NewsfeedPosition) -> String {
    json!({
        "@type": "readNewsfeed",
        "@extra": extra.as_extra(),
        "chat_folder_id": chat_folder_id,
        "position": position_value(Some(position)),
    })
    .to_string()
}

/// `getRecommendedNewsfeed limit:int32 refresh:Bool = NewsfeedRecommendations;`
pub fn get_recommended_newsfeed(extra: RequestId, limit: i32, refresh: bool) -> String {
    json!({
        "@type": "getRecommendedNewsfeed",
        "@extra": extra.as_extra(),
        "limit": limit,
        "refresh": refresh,
    })
    .to_string()
}

/// `searchRecommendedNewsfeed query:string limit:int32 = NewsfeedRecommendations;`
pub fn search_recommended_newsfeed(extra: RequestId, query: &str, limit: i32) -> String {
    json!({
        "@type": "searchRecommendedNewsfeed",
        "@extra": extra.as_extra(),
        "query": query,
        "limit": limit,
    })
    .to_string()
}

/// `getNewsfeedInterestCategories = NewsfeedInterestCategories;`
pub fn get_newsfeed_interest_categories(extra: RequestId) -> String {
    json!({
        "@type": "getNewsfeedInterestCategories",
        "@extra": extra.as_extra(),
    })
    .to_string()
}

/// `setNewsfeedInterestCategories category_ids:vector<int32> = Ok;`
pub fn set_newsfeed_interest_categories(extra: RequestId, category_ids: &[i32]) -> String {
    json!({
        "@type": "setNewsfeedInterestCategories",
        "@extra": extra.as_extra(),
        "category_ids": category_ids,
    })
    .to_string()
}

/// `setNewsfeedMessageInterest chat_id:int53 message_id:int53
/// is_interesting:Bool = Ok;`
pub fn set_newsfeed_message_interest(
    extra: RequestId,
    chat_id: i64,
    message_id: i64,
    is_interesting: bool,
) -> String {
    json!({
        "@type": "setNewsfeedMessageInterest",
        "@extra": extra.as_extra(),
        "chat_id": chat_id,
        "message_id": message_id,
        "is_interesting": is_interesting,
    })
    .to_string()
}

/// What one `sendNewsfeedEvent` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewsfeedEvent {
    pub chat_id: i64,
    /// 0 for `HideChat` and `OpenChat` not tied to a message.
    pub message_id: i64,
    pub action: NewsfeedAction,
    /// 0 when unknown.
    pub duration_ms: i32,
    pub source: Option<MessageSource>,
    pub recommendation: Option<NewsfeedRecommendation>,
}

/// `sendNewsfeedEvent chat_id:int53 message_id:int53 action:NewsfeedAction
/// duration_ms:int32 source:MessageSource
/// recommendation:newsfeedRecommendation = Ok;`
pub fn send_newsfeed_event(extra: RequestId, event: &NewsfeedEvent) -> String {
    json!({
        "@type": "sendNewsfeedEvent",
        "@extra": extra.as_extra(),
        "chat_id": event.chat_id,
        "message_id": event.message_id,
        "action": event.action.value(),
        "duration_ms": event.duration_ms.max(0),
        "source": MessageSource::value(event.source),
        "recommendation": recommendation_value(event.recommendation.as_ref()),
    })
    .to_string()
}

/// `getNewsfeedSponsoredMessages for_recommendations:Bool = NewsfeedSponsoredMessages;`
pub fn get_newsfeed_sponsored_messages(extra: RequestId, for_recommendations: bool) -> String {
    json!({
        "@type": "getNewsfeedSponsoredMessages",
        "@extra": extra.as_extra(),
        "for_recommendations": for_recommendations,
    })
    .to_string()
}

/// `viewNewsfeedSponsoredMessage message_id:int53 = Ok;`
pub fn view_newsfeed_sponsored_message(extra: RequestId, message_id: i64) -> String {
    json!({
        "@type": "viewNewsfeedSponsoredMessage",
        "@extra": extra.as_extra(),
        "message_id": message_id,
    })
    .to_string()
}

/// `clickNewsfeedSponsoredMessage message_id:int53 is_media_click:Bool
/// from_fullscreen:Bool = Ok;`
pub fn click_newsfeed_sponsored_message(
    extra: RequestId,
    message_id: i64,
    is_media_click: bool,
    from_fullscreen: bool,
) -> String {
    json!({
        "@type": "clickNewsfeedSponsoredMessage",
        "@extra": extra.as_extra(),
        "message_id": message_id,
        "is_media_click": is_media_click,
        "from_fullscreen": from_fullscreen,
    })
    .to_string()
}

/// `reportNewsfeedSponsoredMessage message_id:int53 option_id:bytes =
/// ReportSponsoredResult;` `option_id` is the base64 `bytes` an earlier
/// `reportSponsoredResultOptionRequired` offered; empty for the first ask.
pub fn report_newsfeed_sponsored_message(
    extra: RequestId,
    message_id: i64,
    option_id: &str,
) -> String {
    json!({
        "@type": "reportNewsfeedSponsoredMessage",
        "@extra": extra.as_extra(),
        "message_id": message_id,
        "option_id": option_id,
    })
    .to_string()
}

/// `toggleChatIsHiddenFromChatLists chat_id:int53
/// is_hidden_from_chat_lists:Bool = ChatJoinResult;`
pub fn toggle_chat_is_hidden_from_chat_lists(
    extra: RequestId,
    chat_id: i64,
    is_hidden_from_chat_lists: bool,
) -> String {
    json!({
        "@type": "toggleChatIsHiddenFromChatLists",
        "@extra": extra.as_extra(),
        "chat_id": chat_id,
        "is_hidden_from_chat_lists": is_hidden_from_chat_lists,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: String) -> Value {
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn get_and_read_newsfeed_requests() {
        let req = parse(get_newsfeed(RequestId(1), 0, None, true, -10, 50));
        assert_eq!(req["@type"], "getNewsfeed");
        assert_eq!(req["@extra"], "1");
        assert_eq!(req["chat_folder_id"], 0);
        assert!(req["from_position"].is_null());
        assert_eq!(req["from_read_position"], true);
        assert_eq!(req["offset"], -10);
        assert_eq!(req["limit"], 50);

        let pos = NewsfeedPosition {
            date: 1700000000,
            chat_id: -1001,
            message_id: 42,
        };
        let req2 = parse(get_newsfeed(RequestId(2), 5, Some(&pos), false, 0, 20));
        assert_eq!(req2["from_position"]["@type"], "newsfeedPosition");
        assert_eq!(req2["from_position"]["date"], 1700000000);
        assert_eq!(req2["from_position"]["chat_id"], -1001);
        assert_eq!(req2["from_position"]["message_id"], 42);

        let read = parse(read_newsfeed(RequestId(3), 5, &pos));
        assert_eq!(read["@type"], "readNewsfeed");
        assert_eq!(read["chat_folder_id"], 5);
        assert_eq!(read["position"]["message_id"], 42);
    }

    #[test]
    fn recommended_search_and_interest_requests() {
        let rec = parse(get_recommended_newsfeed(RequestId(4), 100, true));
        assert_eq!(rec["@type"], "getRecommendedNewsfeed");
        assert_eq!(rec["limit"], 100);
        assert_eq!(rec["refresh"], true);

        let search = parse(search_recommended_newsfeed(RequestId(5), "rust", 50));
        assert_eq!(search["@type"], "searchRecommendedNewsfeed");
        assert_eq!(search["query"], "rust");
        assert_eq!(search["limit"], 50);

        let get_cats = parse(get_newsfeed_interest_categories(RequestId(6)));
        assert_eq!(get_cats["@type"], "getNewsfeedInterestCategories");

        let set_cats = parse(set_newsfeed_interest_categories(RequestId(7), &[1, 3, 9]));
        assert_eq!(set_cats["@type"], "setNewsfeedInterestCategories");
        assert_eq!(set_cats["category_ids"], json!([1, 3, 9]));

        let msg_int = parse(set_newsfeed_message_interest(
            RequestId(8),
            -1009,
            55,
            false,
        ));
        assert_eq!(msg_int["@type"], "setNewsfeedMessageInterest");
        assert_eq!(msg_int["chat_id"], -1009);
        assert_eq!(msg_int["message_id"], 55);
        assert_eq!(msg_int["is_interesting"], false);
    }

    #[test]
    fn send_newsfeed_event_all_actions_and_media_types() {
        let actions = [
            (NewsfeedAction::ShareMessage, "newsfeedActionShareMessage"),
            (
                NewsfeedAction::CopyMessageLink,
                "newsfeedActionCopyMessageLink",
            ),
            (
                NewsfeedAction::OpenLink { is_in_app: true },
                "newsfeedActionOpenLink",
            ),
            (
                NewsfeedAction::OpenMedia {
                    file_type: NewsfeedMediaType::Photo,
                },
                "newsfeedActionOpenMedia",
            ),
            (NewsfeedAction::HideChat, "newsfeedActionHideChat"),
            (NewsfeedAction::OpenChat, "newsfeedActionOpenChat"),
            (NewsfeedAction::OpenMessage, "newsfeedActionOpenMessage"),
            (
                NewsfeedAction::OpenInstantView,
                "newsfeedActionOpenInstantView",
            ),
        ];
        for (idx, (action, expected_type)) in actions.iter().enumerate() {
            let v = parse(send_newsfeed_event(
                RequestId(10 + idx as u64),
                &NewsfeedEvent {
                    chat_id: -1001,
                    message_id: 7,
                    action: *action,
                    duration_ms: -5,
                    source: Some(MessageSource::Newsfeed),
                    recommendation: Some(NewsfeedRecommendation {
                        recommendation_id: 9007199254740993,
                        rank: 4,
                    }),
                },
            ));
            assert_eq!(v["@type"], "sendNewsfeedEvent");
            assert_eq!(v["action"]["@type"], *expected_type);
            assert_eq!(v["duration_ms"], 0);
            assert_eq!(v["source"]["@type"], "messageSourceNewsfeed");
            assert_eq!(v["recommendation"]["@type"], "newsfeedRecommendation");
            assert_eq!(v["recommendation"]["recommendation_id"], "9007199254740993");
            assert_eq!(v["recommendation"]["rank"], 4);
        }

        let media_types = [
            (NewsfeedMediaType::Animation, "fileTypeAnimation"),
            (NewsfeedMediaType::Audio, "fileTypeAudio"),
            (NewsfeedMediaType::Document, "fileTypeDocument"),
            (NewsfeedMediaType::Photo, "fileTypePhoto"),
            (NewsfeedMediaType::Video, "fileTypeVideo"),
            (NewsfeedMediaType::VideoNote, "fileTypeVideoNote"),
            (NewsfeedMediaType::VoiceNote, "fileTypeVoiceNote"),
        ];
        for (ft, expected) in media_types {
            let v = parse(send_newsfeed_event(
                RequestId(30),
                &NewsfeedEvent {
                    chat_id: -1001,
                    message_id: 8,
                    action: NewsfeedAction::OpenMedia { file_type: ft },
                    duration_ms: 1200,
                    source: None,
                    recommendation: None,
                },
            ));
            assert_eq!(v["action"]["file_type"]["@type"], expected);
            assert_eq!(v["duration_ms"], 1200);
            assert!(v["source"].is_null());
            assert!(v["recommendation"].is_null());
        }
    }

    #[test]
    fn sponsored_and_hide_from_chat_lists_requests() {
        let get_ads = parse(get_newsfeed_sponsored_messages(RequestId(40), true));
        assert_eq!(get_ads["@type"], "getNewsfeedSponsoredMessages");
        assert_eq!(get_ads["for_recommendations"], true);

        let view_ad = parse(view_newsfeed_sponsored_message(RequestId(41), 88));
        assert_eq!(view_ad["@type"], "viewNewsfeedSponsoredMessage");
        assert_eq!(view_ad["message_id"], 88);

        let click_ad = parse(click_newsfeed_sponsored_message(
            RequestId(42),
            88,
            true,
            false,
        ));
        assert_eq!(click_ad["@type"], "clickNewsfeedSponsoredMessage");
        assert_eq!(click_ad["is_media_click"], true);
        assert_eq!(click_ad["from_fullscreen"], false);

        let report_ad = parse(report_newsfeed_sponsored_message(
            RequestId(43),
            88,
            "b3B0MQ==",
        ));
        assert_eq!(report_ad["@type"], "reportNewsfeedSponsoredMessage");
        assert_eq!(report_ad["option_id"], "b3B0MQ==");

        let hide = parse(toggle_chat_is_hidden_from_chat_lists(
            RequestId(44),
            -1007,
            true,
        ));
        assert_eq!(hide["@type"], "toggleChatIsHiddenFromChatLists");
        assert_eq!(hide["chat_id"], -1007);
        assert_eq!(hide["is_hidden_from_chat_lists"], true);
    }
}
