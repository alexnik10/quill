//! Text composition style, per-chat parameter, and speech AI cleanup requests
//! (TDLib 1.8.69–1.8.72). The compose box itself sends
//! [`super::compose_text_with_ai`] and [`super::fix_text_with_ai`].
use crate::ai_compose::TextCompositionParameters;
use crate::ids::{ChatId, RequestId};
use crate::text::{TextEntity, TextEntityKind, utf8_to_utf16_offset};
use serde_json::{Value, json};

/// `createTextCompositionStyle title:string custom_emoji_id:int64
/// prompt:string show_creator:Bool = TextCompositionStyle`
/// (`schema/td_api.tl:13021`).
pub fn create_text_composition_style(
    extra: RequestId,
    title: &str,
    custom_emoji_id: i64,
    prompt: &str,
    show_creator: bool,
) -> String {
    json!({
        "@type": "createTextCompositionStyle",
        "@extra": extra.as_extra(),
        "title": title,
        "custom_emoji_id": custom_emoji_id.to_string(),
        "prompt": prompt,
        "show_creator": show_creator,
    })
    .to_string()
}

/// `editTextCompositionStyle name:string title:string custom_emoji_id:int64
/// prompt:string show_creator:Bool = TextCompositionStyle` (`:13029`).
pub fn edit_text_composition_style(
    extra: RequestId,
    name: &str,
    title: &str,
    custom_emoji_id: i64,
    prompt: &str,
    show_creator: bool,
) -> String {
    json!({
        "@type": "editTextCompositionStyle",
        "@extra": extra.as_extra(),
        "name": name,
        "title": title,
        "custom_emoji_id": custom_emoji_id.to_string(),
        "prompt": prompt,
        "show_creator": show_creator,
    })
    .to_string()
}

/// `getTextCompositionStyleExample name:string example_number:int32 =
/// TextCompositionStyleExample` (`:13041`).
pub fn get_text_composition_style_example(
    extra: RequestId,
    name: &str,
    example_number: i32,
) -> String {
    json!({
        "@type": "getTextCompositionStyleExample",
        "@extra": extra.as_extra(),
        "name": name,
        "example_number": example_number,
    })
    .to_string()
}

/// The style methods that take only the style's name:
/// `deleteTextCompositionStyle` (`:13033`), `searchTextCompositionStyle`
/// (`:13036`), `addTextCompositionStyle` (`:13046`) and
/// `removeTextCompositionStyle` (`:13050`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleByName {
    Delete,
    Search,
    Add,
    Remove,
}

pub fn text_composition_style_by_name(extra: RequestId, method: StyleByName, name: &str) -> String {
    let method = match method {
        StyleByName::Delete => "deleteTextCompositionStyle",
        StyleByName::Search => "searchTextCompositionStyle",
        StyleByName::Add => "addTextCompositionStyle",
        StyleByName::Remove => "removeTextCompositionStyle",
    };
    json!({
        "@type": method,
        "@extra": extra.as_extra(),
        "name": name,
    })
    .to_string()
}

/// `setChatTextCompositionParameters chat_id:int53
/// text_composition_parameters:textCompositionParameters = Ok`
/// (`schema/td_api.tl:15498`). Pass `None` (or all-empty parameters) to
/// serialize `null` and reset per-chat auto-rewrite parameters. Not
/// supported in secret chats.
pub fn set_chat_text_composition_parameters(
    extra: RequestId,
    chat_id: ChatId,
    parameters: Option<&TextCompositionParameters>,
) -> String {
    let params = parameters.and_then(TextCompositionParameters::normalized);
    let params_json = match params {
        Some(p) => json!({
            "@type": "textCompositionParameters",
            "translate_to_language_code": p.translate_to_language_code,
            "style_name": p.style_name,
            "add_emojis": p.add_emojis,
            "fix_text": p.fix_text,
        }),
        None => Value::Null,
    };
    json!({
        "@type": "setChatTextCompositionParameters",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "text_composition_parameters": params_json,
    })
    .to_string()
}

/// `fixRecognizedTextWithAi text:formattedText = FormattedText`
/// (`schema/td_api.tl:14005`): cleans up and punctuates recognized speech text.
/// Raw transcript text MUST NOT be parsed as composer markup. Must not be used
/// in secret chats.
pub fn fix_recognized_text_with_ai(
    extra: RequestId,
    text: &str,
    entities: &[TextEntity],
) -> String {
    let entities_json: Vec<Value> = entities
        .iter()
        .filter_map(|entity| plain_entity_json(text, entity))
        .collect();
    json!({
        "@type": "fixRecognizedTextWithAi",
        "@extra": extra.as_extra(),
        "text": {
            "@type": "formattedText",
            "text": text,
            "entities": entities_json,
        },
    })
    .to_string()
}

/// `fixRecognizedRichMessageWithAi message:inputRichMessage = RichMessage`
/// (`schema/td_api.tl:14011`). `message` is the `inputRichMessage` object
/// built by `quill::rich::input_rich_message`. Must not be used in secret chats.
pub fn fix_recognized_rich_message_with_ai(extra: RequestId, message: &Value) -> String {
    json!({
        "@type": "fixRecognizedRichMessageWithAi",
        "@extra": extra.as_extra(),
        "message": message,
    })
    .to_string()
}

fn plain_entity_json(text: &str, entity: &TextEntity) -> Option<Value> {
    let start = utf8_to_utf16_offset(text, entity.utf8_start).ok()?;
    let end = utf8_to_utf16_offset(text, entity.utf8_end).ok()?;
    if end <= start {
        return None;
    }
    let kind = match &entity.kind {
        TextEntityKind::Url => json!({"@type": "textEntityTypeUrl"}),
        TextEntityKind::TextUrl { url } => json!({"@type": "textEntityTypeTextUrl", "url": url}),
        TextEntityKind::Bold => json!({"@type": "textEntityTypeBold"}),
        TextEntityKind::Italic => json!({"@type": "textEntityTypeItalic"}),
        TextEntityKind::Underline => json!({"@type": "textEntityTypeUnderline"}),
        TextEntityKind::Strikethrough => json!({"@type": "textEntityTypeStrikethrough"}),
        TextEntityKind::Spoiler => json!({"@type": "textEntityTypeSpoiler"}),
        TextEntityKind::Code => json!({"@type": "textEntityTypeCode"}),
        TextEntityKind::Pre => json!({"@type": "textEntityTypePre"}),
        TextEntityKind::PreCode { language } => {
            json!({"@type": "textEntityTypePreCode", "language": language})
        }
        TextEntityKind::BlockQuote => json!({"@type": "textEntityTypeBlockQuote"}),
        TextEntityKind::ExpandableBlockQuote => {
            json!({"@type": "textEntityTypeExpandableBlockQuote"})
        }
        TextEntityKind::CustomEmoji { custom_emoji_id } => json!({
            "@type": "textEntityTypeCustomEmoji",
            "custom_emoji_id": custom_emoji_id.to_string(),
        }),
        TextEntityKind::Mention => json!({"@type": "textEntityTypeMention"}),
        TextEntityKind::MentionName { user_id } => {
            json!({"@type": "textEntityTypeMentionName", "user_id": user_id})
        }
        TextEntityKind::Hashtag => json!({"@type": "textEntityTypeHashtag"}),
        TextEntityKind::Cashtag => json!({"@type": "textEntityTypeCashtag"}),
        TextEntityKind::BotCommand => json!({"@type": "textEntityTypeBotCommand"}),
        TextEntityKind::EmailAddress => json!({"@type": "textEntityTypeEmailAddress"}),
        TextEntityKind::PhoneNumber => json!({"@type": "textEntityTypePhoneNumber"}),
        TextEntityKind::BankCardNumber => json!({"@type": "textEntityTypeBankCardNumber"}),
        TextEntityKind::TonAddress => json!({"@type": "textEntityTypeTonAddress"}),
        TextEntityKind::MediaTimestamp { seconds } => {
            json!({"@type": "textEntityTypeMediaTimestamp", "media_timestamp": seconds})
        }
        TextEntityKind::DateTime { unix_time, format } => json!({
            "@type": "textEntityTypeDateTime",
            "unix_time": unix_time,
            "formatting_type": format.to_json(),
        }),
    };
    Some(json!({
        "@type": "textEntity",
        "offset": start,
        "length": end - start,
        "type": kind,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_text_composition_parameters_serializes_set_and_reset() {
        let params = TextCompositionParameters {
            translate_to_language_code: "es".into(),
            style_name: "pirate".into(),
            add_emojis: true,
            fix_text: false,
        };
        let set_val: Value = serde_json::from_str(&set_chat_text_composition_parameters(
            RequestId(10),
            ChatId(42),
            Some(&params),
        ))
        .unwrap();
        assert_eq!(set_val["@type"], "setChatTextCompositionParameters");
        assert_eq!(set_val["@extra"], "10");
        assert_eq!(set_val["chat_id"], 42);
        assert_eq!(
            set_val["text_composition_parameters"],
            json!({
                "@type": "textCompositionParameters",
                "translate_to_language_code": "es",
                "style_name": "pirate",
                "add_emojis": true,
                "fix_text": false,
            })
        );

        let reset_val: Value = serde_json::from_str(&set_chat_text_composition_parameters(
            RequestId(11),
            ChatId(42),
            None,
        ))
        .unwrap();
        assert_eq!(reset_val["text_composition_parameters"], Value::Null);
    }

    #[test]
    fn fix_recognized_text_keeps_raw_speech_unparsed() {
        let raw = "uh *stars* and _underscores_ hello";
        let val: Value =
            serde_json::from_str(&fix_recognized_text_with_ai(RequestId(12), raw, &[])).unwrap();
        assert_eq!(val["@type"], "fixRecognizedTextWithAi");
        assert_eq!(val["text"]["@type"], "formattedText");
        assert_eq!(val["text"]["text"], raw);
        assert_eq!(val["text"]["entities"], json!([]));
    }

    #[test]
    fn fix_recognized_rich_message_serializes_input_rich_message() {
        let rich = crate::rich::input_rich_message(&[crate::rich::RichBlock::Paragraph {
            text: "recognized words".into(),
            entities: Vec::new(),
            buttons: Vec::new(),
        }])
        .expect("input rich message");
        let val: Value =
            serde_json::from_str(&fix_recognized_rich_message_with_ai(RequestId(13), &rich))
                .unwrap();
        assert_eq!(val["@type"], "fixRecognizedRichMessageWithAi");
        assert_eq!(val["@extra"], "13");
        assert_eq!(val["message"], rich);
    }
}
