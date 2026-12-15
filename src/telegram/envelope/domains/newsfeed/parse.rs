//! Parses the TDLib 1.8.72 Newsfeed objects.
use super::*;
use serde_json::Value;

/// The Newsfeed domain's TDLib types; `Ok(None)` leaves `type_name` to the
/// other domains.
pub(crate) fn parse_newsfeed_payload(
    type_name: &str,
    value: &Value,
) -> Result<Option<EnvelopePayload>, ParseError> {
    let payload = match type_name {
        "updateNewsfeedReadPosition" => NewsfeedPayload::UpdateReadPosition {
            chat_folder_id: json_i32(value.get("chat_folder_id"), 0),
            read_position: parse_newsfeed_position(value.get("read_position"))?,
        },
        "newsfeedRecommendations" => {
            NewsfeedPayload::Recommendations(parse_newsfeed_recommendations(value))
        }
        "newsfeedInterestCategories" => {
            NewsfeedPayload::InterestCategories(parse_interest_categories(value))
        }
        "newsfeedSponsoredMessages" => {
            NewsfeedPayload::SponsoredMessages(parse_newsfeed_sponsored(value))
        }
        _ => return Ok(None),
    };
    Ok(Some(EnvelopePayload::Newsfeed(payload)))
}

/// `newsfeedPosition`.
pub(crate) fn parse_newsfeed_position(
    value: Option<&Value>,
) -> Result<NewsfeedPosition, ParseError> {
    let value = value
        .filter(|v| v.get("@type").and_then(Value::as_str) == Some("newsfeedPosition"))
        .ok_or(ParseError::MissingField)?;
    Ok(NewsfeedPosition {
        date: json_i32(value.get("date"), 0),
        chat_id: int53(value.get("chat_id"))?,
        message_id: int53(value.get("message_id"))?,
    })
}

fn parse_messages(value: Option<&Value>) -> Vec<ParsedMessage> {
    value
        .and_then(Value::as_array)
        .map(|messages| {
            messages
                .iter()
                .filter_map(|m| parse_message(m).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// One `NewsfeedItem`; `None` for an unknown kind or a message that does
/// not parse.
fn parse_newsfeed_item(value: &Value) -> Option<NewsfeedItem> {
    match value.get("@type").and_then(Value::as_str)? {
        "newsfeedItemMessage" => Some(NewsfeedItem::Message {
            message: Box::new(parse_message(value.get("message")?).ok()?),
            recommendation_rank: json_i32(value.get("recommendation_rank"), 0),
        }),
        "newsfeedItemMessageAlbum" => {
            let messages = parse_messages(value.get("messages"));
            (!messages.is_empty()).then(|| NewsfeedItem::MessageAlbum {
                messages,
                first_recommendation_rank: json_i32(value.get("first_recommendation_rank"), 0),
            })
        }
        "newsfeedItemInterestCategories" => Some(NewsfeedItem::InterestCategories),
        _ => None,
    }
}

fn parse_newsfeed_recommendations(value: &Value) -> NewsfeedRecommendations {
    NewsfeedRecommendations {
        recommendation_id: int64(value.get("recommendation_id")).unwrap_or(0),
        items: value
            .get("items")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_newsfeed_item).collect())
            .unwrap_or_default(),
    }
}

fn parse_interest_categories(value: &Value) -> NewsfeedInterestCategories {
    NewsfeedInterestCategories {
        categories: value
            .get("categories")
            .and_then(Value::as_array)
            .map(|categories| {
                categories
                    .iter()
                    .map(|category| NewsfeedInterestCategory {
                        id: json_i32(category.get("id"), 0),
                        title: json_field_str(category, "title"),
                        emoji: json_field_str(category, "emoji"),
                        custom_emoji_id: int64(category.get("custom_emoji_id")).unwrap_or(0),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        selected_category_ids: value
            .get("selected_category_ids")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().map(|id| json_i32(Some(id), 0)).collect())
            .unwrap_or_default(),
    }
}

fn parse_newsfeed_sponsored(value: &Value) -> NewsfeedSponsoredMessages {
    let mut messages = Vec::new();
    let mut files = Vec::new();
    for entry in value
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Ok((message, message_files)) = parse_sponsored_message(entry) {
            messages.push(message);
            files.extend(message_files);
        }
    }
    files.retain(|file| file.id.0 != 0);
    NewsfeedSponsoredMessages {
        messages,
        files,
        messages_before_first: json_i32(value.get("messages_before_first"), 0),
        messages_between: json_i32(value.get("messages_between"), 0),
    }
}
