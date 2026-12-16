//! Translation requests (TDLib 1.8.67 `translateText` / `translateMessageText`).

use crate::ids::{ChatId, MessageId, RequestId};
use crate::translate::TranslationTone;
use serde_json::{Value, json};

/// `translateText text:formattedText to_language_code:string tone:string =
/// FormattedText` (`schema/td_api.tl`, "Translates a text to the given
/// language"). The text goes as plain `formattedText` (a selection has no
/// entities to carry); `tone` is empty, which TDLib reads as "neutral".
pub fn translate_text(extra: RequestId, text: &str, to_language_code: &str) -> String {
    json!({
        "@type": "translateText",
        "@extra": extra.as_extra(),
        "text": { "@type": "formattedText", "text": text, "entities": [] },
        "to_language_code": to_language_code,
        "tone": "",
    })
    .to_string()
}

/// `translateMessageText chat_id:int53 message_id:int53 to_language_code:string
/// tone:string = FormattedText` — "Extracts text or caption of the given
/// message and translates it"; formatting is kept for Premium users. Must not
/// be used in secret chats.
pub fn translate_message_text(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    to_language_code: &str,
) -> String {
    json!({
        "@type": "translateMessageText",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "to_language_code": to_language_code,
        "tone": "",
    })
    .to_string()
}

/// `translateRichMessage message:inputRichMessage to_language_code:string
/// tone:string = RichMessage` (`schema/td_api.tl:13946`). `message` is built by
/// `quill::rich::input_rich_message`. Must not be used in secret chats.
pub fn translate_rich_message(
    extra: RequestId,
    message: &Value,
    to_language_code: &str,
    tone: TranslationTone,
) -> String {
    json!({
        "@type": "translateRichMessage",
        "@extra": extra.as_extra(),
        "message": message,
        "to_language_code": to_language_code,
        "tone": tone.as_tdlib(),
    })
    .to_string()
}

/// `translateMessageRichMessage chat_id:int53 message_id:int53
/// to_language_code:string tone:string = RichMessage`
/// (`schema/td_api.tl:13959`). Must not be used in secret chats.
pub fn translate_message_rich_message(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    to_language_code: &str,
    tone: TranslationTone,
) -> String {
    json!({
        "@type": "translateMessageRichMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "to_language_code": to_language_code,
        "tone": tone.as_tdlib(),
    })
    .to_string()
}

/// `summarizeMessage chat_id:int53 message_id:int53
/// translate_to_language_code:string tone:string = FormattedText`: the AI
/// summary of a message with a `summary_language_code`. An empty
/// `translate_to` keeps the message's language (tdesktop passes the chat's
/// translation language when the chat is shown translated); `tone` is
/// empty, the neutral tone.
pub fn summarize_message(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    translate_to: &str,
) -> String {
    json!({
        "@type": "summarizeMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "translate_to_language_code": translate_to,
        "tone": "",
    })
    .to_string()
}

/// `toggleChatIsTranslatable` (schema 1.8.67, line 13516): whether the
/// translate bar is offered in the chat (tdesktop's "Hide" in the bar
/// menu, `messages.togglePeerTranslations`).
pub fn toggle_chat_is_translatable(
    extra: RequestId,
    chat_id: ChatId,
    is_translatable: bool,
) -> String {
    json!({
        "@type": "toggleChatIsTranslatable",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "is_translatable": is_translatable,
    })
    .to_string()
}

/// `toggleSupergroupHasAutomaticTranslation` (schema 1.8.67, line 15202);
/// requires `can_change_info` and the channel's boost level.
pub fn toggle_supergroup_has_automatic_translation(
    extra: RequestId,
    supergroup_id: i64,
    has_automatic_translation: bool,
) -> String {
    json!({
        "@type": "toggleSupergroupHasAutomaticTranslation",
        "@extra": extra.as_extra(),
        "supergroup_id": supergroup_id,
        "has_automatic_translation": has_automatic_translation,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        translate_message_rich_message, translate_message_text, translate_rich_message,
        translate_text,
    };
    use crate::ids::{ChatId, MessageId, RequestId};
    use crate::translate::TranslationTone;
    use serde_json::Value;

    #[test]
    fn translate_text_request_shape() {
        let v: Value = serde_json::from_str(&translate_text(RequestId(5), "Привет", "en")).unwrap();
        assert_eq!(v["@type"], "translateText");
        assert_eq!(v["text"]["@type"], "formattedText");
        assert_eq!(v["text"]["text"], "Привет");
        assert_eq!(v["text"]["entities"], serde_json::json!([]));
        assert_eq!(v["to_language_code"], "en");
        assert_eq!(v["tone"], "");
    }

    #[test]
    fn translate_message_text_request_shape() {
        let v: Value = serde_json::from_str(&translate_message_text(
            RequestId(6),
            ChatId(-100123),
            MessageId(4096),
            "zh-CN",
        ))
        .unwrap();
        assert_eq!(v["@type"], "translateMessageText");
        assert_eq!(v["chat_id"], -100123);
        assert_eq!(v["message_id"], 4096);
        assert_eq!(v["to_language_code"], "zh-CN");
    }

    #[test]
    fn translate_rich_requests_carry_tone_and_message() {
        let rich = crate::rich::input_rich_message(&[crate::rich::RichBlock::Paragraph {
            text: "Привет".into(),
            entities: Vec::new(),
            buttons: Vec::new(),
        }])
        .expect("input rich");
        let draft: Value = serde_json::from_str(&translate_rich_message(
            RequestId(7),
            &rich,
            "en",
            TranslationTone::Formal,
        ))
        .unwrap();
        assert_eq!(draft["@type"], "translateRichMessage");
        assert_eq!(draft["message"], rich);
        assert_eq!(draft["to_language_code"], "en");
        assert_eq!(draft["tone"], "formal");

        let msg: Value = serde_json::from_str(&translate_message_rich_message(
            RequestId(8),
            ChatId(-100500),
            MessageId(77),
            "es",
            TranslationTone::Casual,
        ))
        .unwrap();
        assert_eq!(msg["@type"], "translateMessageRichMessage");
        assert_eq!(msg["chat_id"], -100500);
        assert_eq!(msg["message_id"], 77);
        assert_eq!(msg["to_language_code"], "es");
        assert_eq!(msg["tone"], "casual");
    }
}
