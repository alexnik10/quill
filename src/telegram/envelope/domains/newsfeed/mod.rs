//! TDLib 1.8.72 Newsfeed answers and updates: the read position of a
//! feed, the recommended ("For You") lists, the interest categories and
//! the feed's sponsored messages. `getNewsfeed` answers `messages`,
//! `reportNewsfeedSponsoredMessage` a `ReportSponsoredResult` and
//! `toggleChatIsHiddenFromChatLists` a `ChatJoinResult`; those keep their
//! domains' parsers and reach the newsfeed reducer by the request's
//! purpose.
mod parse;

use crate::telegram::envelope::*;
pub(crate) use parse::parse_newsfeed_payload;

/// `newsfeedPosition`: where a message sits in a chronological feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NewsfeedPosition {
    pub date: i32,
    pub chat_id: i64,
    pub message_id: i64,
}

impl NewsfeedPosition {
    /// The feed's order key: newer messages sort higher.
    pub fn order(&self) -> (i32, i64, i64) {
        (self.date, self.message_id, self.chat_id)
    }

    /// The position of a message in the feed.
    pub fn of_message(message: &ParsedMessage) -> Self {
        Self {
            date: message.date,
            chat_id: message.chat_id.0,
            message_id: message.id.0,
        }
    }
}

/// `newsfeedRecommendation`: the list and rank that led to a message, as
/// `sendNewsfeedEvent` and `sendMessageViewMetrics` take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NewsfeedRecommendation {
    pub recommendation_id: i64,
    pub rank: i32,
}

/// `NewsfeedItem`: one entry of a recommended list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsfeedItem {
    /// `newsfeedItemMessage`; `recommendation_rank` is 1-based.
    Message {
        message: Box<ParsedMessage>,
        recommendation_rank: i32,
    },
    /// `newsfeedItemMessageAlbum`: the album's messages by increasing id;
    /// the others follow `first_recommendation_rank` consecutively.
    MessageAlbum {
        messages: Vec<ParsedMessage>,
        first_recommendation_rank: i32,
    },
    /// `newsfeedItemInterestCategories`: the block that picks interest
    /// categories.
    InterestCategories,
}

impl NewsfeedItem {
    /// The rank of `message_id` of `chat_id` in this item, if it holds it.
    pub fn rank_of(&self, chat_id: i64, message_id: i64) -> Option<i32> {
        match self {
            Self::Message {
                message,
                recommendation_rank,
            } => (message.chat_id.0 == chat_id && message.id.0 == message_id)
                .then_some(*recommendation_rank),
            Self::MessageAlbum {
                messages,
                first_recommendation_rank,
            } => messages
                .iter()
                .position(|m| m.chat_id.0 == chat_id && m.id.0 == message_id)
                .and_then(|index| i32::try_from(index).ok())
                .map(|index| first_recommendation_rank.saturating_add(index)),
            Self::InterestCategories => None,
        }
    }

    /// The messages this item shows.
    pub fn messages(&self) -> &[ParsedMessage] {
        match self {
            Self::Message { message, .. } => std::slice::from_ref(message.as_ref()),
            Self::MessageAlbum { messages, .. } => messages,
            Self::InterestCategories => &[],
        }
    }
}

/// `newsfeedRecommendations`: one recommended list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewsfeedRecommendations {
    pub recommendation_id: i64,
    pub items: Vec<NewsfeedItem>,
}

impl NewsfeedRecommendations {
    /// The recommendation that led to `message_id` of `chat_id`, when this
    /// list holds it.
    pub fn recommendation_of(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Option<NewsfeedRecommendation> {
        self.items
            .iter()
            .find_map(|item| item.rank_of(chat_id, message_id))
            .map(|rank| NewsfeedRecommendation {
                recommendation_id: self.recommendation_id,
                rank,
            })
    }
}

/// `newsfeedInterestCategory`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewsfeedInterestCategory {
    pub id: i32,
    pub title: String,
    /// May be empty.
    pub emoji: String,
    /// 0 when none.
    pub custom_emoji_id: i64,
}

/// `newsfeedInterestCategories`: the categories and the person's choice.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewsfeedInterestCategories {
    pub categories: Vec<NewsfeedInterestCategory>,
    pub selected_category_ids: Vec<i32>,
}

/// `newsfeedSponsoredMessages`, with the files their content carries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewsfeedSponsoredMessages {
    pub messages: Vec<SponsoredMessage>,
    pub files: Vec<ParsedFile>,
    /// Feed messages shown before the first sponsored one.
    pub messages_before_first: i32,
    /// Feed messages shown between two sponsored ones.
    pub messages_between: i32,
}

/// Payloads for the Newsfeed; wrapped as [`EnvelopePayload::Newsfeed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsfeedPayload {
    /// `updateNewsfeedReadPosition`; `chat_folder_id` 0 is the feed of all
    /// joined channels.
    UpdateReadPosition {
        chat_folder_id: i32,
        read_position: NewsfeedPosition,
    },
    /// `newsfeedRecommendations`: `getRecommendedNewsfeed` and
    /// `searchRecommendedNewsfeed`.
    Recommendations(NewsfeedRecommendations),
    /// `newsfeedInterestCategories`: `getNewsfeedInterestCategories`.
    InterestCategories(NewsfeedInterestCategories),
    /// `newsfeedSponsoredMessages`: `getNewsfeedSponsoredMessages`.
    SponsoredMessages(NewsfeedSponsoredMessages),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{ChatId, MessageId};

    fn sample_message_json(chat_id: i64, id: i64, date: i32) -> String {
        format!(
            r#"{{"@type":"message","id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hello {id}","entities":[]}}}}}}"#
        )
    }

    #[test]
    fn parse_update_newsfeed_read_position_and_ordering() {
        let json = r#"{"@type":"updateNewsfeedReadPosition","chat_folder_id":7,"read_position":{"@type":"newsfeedPosition","date":1700000100,"chat_id":-100123,"message_id":4096}}"#;
        let env = parse_envelope(json).unwrap();
        assert_eq!(
            env.payload,
            EnvelopePayload::Newsfeed(NewsfeedPayload::UpdateReadPosition {
                chat_folder_id: 7,
                read_position: NewsfeedPosition {
                    date: 1700000100,
                    chat_id: -100123,
                    message_id: 4096,
                },
            })
        );

        let older = NewsfeedPosition {
            date: 100,
            chat_id: -1001,
            message_id: 10,
        };
        let newer = NewsfeedPosition {
            date: 100,
            chat_id: -1001,
            message_id: 11,
        };
        assert!(newer.order() > older.order());

        // Missing read_position errors cleanly.
        let bad = r#"{"@type":"updateNewsfeedReadPosition","chat_folder_id":0}"#;
        assert!(parse_envelope(bad).is_err());
    }

    #[test]
    fn parse_newsfeed_recommendations_all_item_kinds_and_ranks() {
        let m1 = sample_message_json(-1001, 100, 1000);
        let m2 = sample_message_json(-1002, 200, 1001);
        let m3 = sample_message_json(-1002, 201, 1001);
        let json = format!(
            r#"{{
                "@type":"newsfeedRecommendations",
                "@extra":"9",
                "recommendation_id":"987654321012345",
                "items":[
                    {{"@type":"newsfeedItemMessage","message":{m1},"recommendation_rank":1}},
                    {{"@type":"newsfeedItemMessageAlbum","messages":[{m2},{m3}],"first_recommendation_rank":2}},
                    {{"@type":"newsfeedItemMessageAlbum","messages":[],"first_recommendation_rank":5}},
                    {{"@type":"newsfeedItemInterestCategories"}},
                    {{"@type":"newsfeedItemFutureUnknown"}}
                ]
            }}"#
        );
        let env = parse_envelope(&json).unwrap();
        let EnvelopePayload::Newsfeed(NewsfeedPayload::Recommendations(recs)) = env.payload else {
            panic!("expected Recommendations");
        };
        assert_eq!(recs.recommendation_id, 987_654_321_012_345);
        assert_eq!(recs.items.len(), 3);
        assert_eq!(
            recs.recommendation_of(-1001, 100),
            Some(NewsfeedRecommendation {
                recommendation_id: 987_654_321_012_345,
                rank: 1,
            })
        );
        assert_eq!(
            recs.recommendation_of(-1002, 200),
            Some(NewsfeedRecommendation {
                recommendation_id: 987_654_321_012_345,
                rank: 2,
            })
        );
        assert_eq!(
            recs.recommendation_of(-1002, 201),
            Some(NewsfeedRecommendation {
                recommendation_id: 987_654_321_012_345,
                rank: 3,
            })
        );
        assert_eq!(recs.recommendation_of(-1002, 999), None);
        assert_eq!(recs.items[2], NewsfeedItem::InterestCategories);
        assert!(recs.items[2].messages().is_empty());
    }

    #[test]
    fn parse_newsfeed_interest_categories() {
        let json = r#"{
            "@type":"newsfeedInterestCategories",
            "@extra":"12",
            "categories":[
                {"@type":"newsfeedInterestCategory","id":1,"title":"Tech","emoji":"💻","custom_emoji_id":"555000111"},
                {"@type":"newsfeedInterestCategory","id":2,"title":"News","emoji":"","custom_emoji_id":"0"}
            ],
            "selected_category_ids":[1]
        }"#;
        let env = parse_envelope(json).unwrap();
        let EnvelopePayload::Newsfeed(NewsfeedPayload::InterestCategories(cats)) = env.payload
        else {
            panic!("expected InterestCategories");
        };
        assert_eq!(cats.selected_category_ids, vec![1]);
        assert_eq!(cats.categories.len(), 2);
        assert_eq!(cats.categories[0].id, 1);
        assert_eq!(cats.categories[0].title, "Tech");
        assert_eq!(cats.categories[0].emoji, "💻");
        assert_eq!(cats.categories[0].custom_emoji_id, 555_000_111);
        assert_eq!(cats.categories[1].custom_emoji_id, 0);
    }

    #[test]
    fn parse_newsfeed_sponsored_messages() {
        let json = r#"{
            "@type":"newsfeedSponsoredMessages",
            "@extra":"15",
            "messages":[
                {
                    "@type":"sponsoredMessage",
                    "message_id":777,
                    "is_recommended":true,
                    "can_be_reported":true,
                    "content":{"@type":"messageText","text":{"@type":"formattedText","text":"Ad copy","entities":[]}},
                    "sponsor":{"@type":"messageSponsor","url":"https://t.me/ad","photo":null,"info":""},
                    "title":"Sponsor",
                    "button_text":"Open",
                    "accent_color_id":1,
                    "background_custom_emoji_id":"0",
                    "additional_info":""
                }
            ],
            "messages_before_first":3,
            "messages_between":8
        }"#;
        let env = parse_envelope(json).unwrap();
        let EnvelopePayload::Newsfeed(NewsfeedPayload::SponsoredMessages(ads)) = env.payload else {
            panic!("expected SponsoredMessages");
        };
        assert_eq!(ads.messages.len(), 1);
        assert_eq!(ads.messages[0].message_id, 777);
        assert_eq!(ads.messages_before_first, 3);
        assert_eq!(ads.messages_between, 8);
    }

    #[test]
    fn parse_supergroup_is_hidden_from_chat_lists() {
        let update_json = r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":99,"is_channel":true,"is_hidden_from_chat_lists":true}}"#;
        let env = parse_envelope(update_json).unwrap();
        assert!(matches!(
            env.payload,
            EnvelopePayload::Groups(GroupsPayload::UpdateSupergroup {
                supergroup_id: 99,
                is_hidden_from_chat_lists: true,
                ..
            })
        ));

        let resp_json = r#"{"@type":"supergroup","@extra":"3","id":100,"is_channel":true,"is_hidden_from_chat_lists":true}"#;
        let env = parse_envelope(resp_json).unwrap();
        assert!(matches!(
            env.payload,
            EnvelopePayload::Groups(GroupsPayload::Supergroup {
                supergroup_id: 100,
                is_hidden_from_chat_lists: true,
                ..
            })
        ));

        // Check `NewsfeedPosition::of_message`
        let msg_json = sample_message_json(-10055, 500, 1700000200);
        let msg_val: serde_json::Value = serde_json::from_str(&msg_json).unwrap();
        let parsed = parse_message(&msg_val).unwrap();
        assert_eq!(parsed.chat_id, ChatId(-10055));
        assert_eq!(parsed.id, MessageId(500));
        assert_eq!(
            NewsfeedPosition::of_message(&parsed),
            NewsfeedPosition {
                date: 1700000200,
                chat_id: -10055,
                message_id: 500,
            }
        );
    }
}
