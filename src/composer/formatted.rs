//! A message's text with its entities, as an edit carries it from the
//! message into the field and back to TDLib: no markup in between, so what
//! the field shows is what is sent and literal `**` stays literal (tdesktop
//! `PrepareEditText` fills the field with the original text and
//! `ConvertEntitiesToTextTags` of its entities,
//! `chat_helpers/message_field.cpp`).
#![deny(clippy::indexing_slicing)]

use serde_json::{Value, json};

use super::{ComposerEntity, FormatKind, date_link_time, mention_user_id, parse_format_markup};
use crate::composer_doc::ComposerDoc;
use crate::text::date_time_format::DateTimeFormat;
use crate::text::{TextEntity, TextEntityKind, utf8_to_utf16_offset};

/// Text and entities; entity ranges are UTF-8 byte offsets into `text`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormattedText {
    pub text: String,
    pub entities: Vec<TextEntity>,
}

impl FormattedText {
    pub fn new(text: impl Into<String>, entities: Vec<TextEntity>) -> Self {
        Self {
            text: text.into(),
            entities,
        }
    }

    /// The formatting a composer field holds for this text, trimmed: the
    /// form two of these are compared in. What TDLib finds by itself (links,
    /// `@username`, hashtags…) is left out.
    pub fn canonical(&self) -> Self {
        ComposerDoc::from_formatted(self).to_formatted()
    }

    /// Without the white space around the text; entities move with it. The
    /// left side stops at the first code block or code span, whose
    /// indentation is part of it (tdesktop `FirstMonospaceOffset`,
    /// lib_ui `text_entity.cpp`).
    pub fn trimmed(&self) -> Self {
        let monospace = self
            .entities
            .iter()
            .filter(|entity| {
                matches!(
                    entity.kind,
                    TextEntityKind::Code | TextEntityKind::Pre | TextEntityKind::PreCode { .. }
                )
            })
            .map(|entity| entity.utf8_start)
            .min();
        let blank = self.text.len() - self.text.trim_start().len();
        let start = monospace.map_or(blank, |at| at.min(blank));
        let text = self.text.get(start..).unwrap_or(&self.text).trim_end();
        let entities = self
            .entities
            .iter()
            .filter_map(|entity| {
                let utf8_start = entity.utf8_start.saturating_sub(start).min(text.len());
                let utf8_end = entity.utf8_end.saturating_sub(start).min(text.len());
                (utf8_start < utf8_end).then(|| TextEntity {
                    utf8_start,
                    utf8_end,
                    kind: entity.kind.clone(),
                })
            })
            .collect();
        Self::new(text, entities)
    }

    /// The length TDLib counts.
    pub fn utf16_len(&self) -> usize {
        self.text.encode_utf16().count()
    }

    /// The `formattedText` object. `strip_quotes` for secret chats, which
    /// have no quote entities.
    pub fn to_json(&self, strip_quotes: bool) -> Value {
        let entities: Vec<Value> = self
            .entities
            .iter()
            .filter_map(|entity| {
                if strip_quotes
                    && matches!(
                        entity.kind,
                        TextEntityKind::BlockQuote | TextEntityKind::ExpandableBlockQuote
                    )
                {
                    return None;
                }
                let start = utf8_to_utf16_offset(&self.text, entity.utf8_start).ok()?;
                let end = utf8_to_utf16_offset(&self.text, entity.utf8_end).ok()?;
                Some(json!({
                    "@type": "textEntity",
                    "offset": start,
                    "length": (end > start).then(|| end - start)?,
                    "type": entity_type_json(&entity.kind)?,
                }))
            })
            .collect();
        json!({"@type": "formattedText", "text": self.text, "entities": entities})
    }
}

/// The entity types a client sends. The others TDLib finds by itself.
fn entity_type_json(kind: &TextEntityKind) -> Option<Value> {
    use TextEntityKind as K;
    let plain = |name: &str| json!({"@type": name});
    Some(match kind {
        K::Bold => plain("textEntityTypeBold"),
        K::Italic => plain("textEntityTypeItalic"),
        K::Underline => plain("textEntityTypeUnderline"),
        K::Strikethrough => plain("textEntityTypeStrikethrough"),
        K::Spoiler => plain("textEntityTypeSpoiler"),
        K::Code => plain("textEntityTypeCode"),
        K::Pre => plain("textEntityTypePre"),
        K::PreCode { language } => {
            json!({"@type": "textEntityTypePreCode", "language": language})
        }
        K::BlockQuote => plain("textEntityTypeBlockQuote"),
        K::ExpandableBlockQuote => plain("textEntityTypeExpandableBlockQuote"),
        K::TextUrl { url } => json!({"@type": "textEntityTypeTextUrl", "url": url}),
        K::MentionName { user_id } => {
            json!({"@type": "textEntityTypeMentionName", "user_id": user_id})
        }
        // int64 ids travel as strings.
        K::CustomEmoji { custom_emoji_id } => json!({
            "@type": "textEntityTypeCustomEmoji",
            "custom_emoji_id": custom_emoji_id.to_string(),
        }),
        K::DateTime { unix_time, format } => json!({
            "@type": "textEntityTypeDateTime",
            "unix_time": unix_time,
            "formatting_type": format.to_json(),
        }),
        K::Url
        | K::Mention
        | K::Hashtag
        | K::Cashtag
        | K::BotCommand
        | K::EmailAddress
        | K::PhoneNumber
        | K::BankCardNumber
        | K::TonAddress
        | K::MediaTimestamp { .. } => return None,
    })
}

pub(super) fn parsed_kind(entity: ComposerEntity) -> Option<TextEntityKind> {
    use TextEntityKind as K;
    Some(match entity.kind {
        FormatKind::Bold => K::Bold,
        FormatKind::Italic => K::Italic,
        FormatKind::Underline => K::Underline,
        FormatKind::Strikethrough => K::Strikethrough,
        FormatKind::Spoiler => K::Spoiler,
        FormatKind::Code => K::Code,
        FormatKind::Pre if entity.language.is_empty() => K::Pre,
        FormatKind::Pre => K::PreCode {
            language: entity.language,
        },
        FormatKind::BlockQuote => K::BlockQuote,
        FormatKind::TextUrl => K::TextUrl { url: entity.url },
        FormatKind::MentionName => K::MentionName {
            user_id: mention_user_id(&entity.url)?,
        },
        FormatKind::DateTime => K::DateTime {
            unix_time: date_link_time(&entity.url)?,
            format: DateTimeFormat::Unset,
        },
        FormatKind::CustomEmoji => K::CustomEmoji {
            custom_emoji_id: entity.url.strip_prefix("tg://emoji?id=")?.parse().ok()?,
        },
    })
}

/// Composer markup, parsed (what a new message's text goes through).
impl From<&str> for FormattedText {
    fn from(markup: &str) -> Self {
        let (text, entities) = parse_format_markup(markup);
        let entities = entities
            .into_iter()
            .filter_map(|entity| {
                let range = entity.bytes.clone();
                Some(TextEntity {
                    utf8_start: range.start,
                    utf8_end: range.end,
                    kind: parsed_kind(entity)?,
                })
            })
            .collect();
        Self::new(text, entities)
    }
}

impl From<&String> for FormattedText {
    fn from(markup: &String) -> Self {
        Self::from(markup.as_str())
    }
}

impl From<&FormattedText> for FormattedText {
    fn from(formatted: &FormattedText) -> Self {
        formatted.clone()
    }
}
