use crate::composer::{
    ComposerEntity, ComposerScheduling, FormatKind, FormattedText, LinkPreviewChoice,
    PreviewMediaSize, QuoteSelection, ReplyItem, SendOptions, parse_format_markup,
};
use crate::ids::TopicId;
use crate::ids::{ChatId, MessageId, RequestId};
use serde_json::{Value, json};

/// Slice G1: reply target for the send builders — a message id plus an
/// optional validated partial quote (`inputTextQuote`, schema 1.8.67
/// line 3056). Replaces bare `Option<MessageId>` wherever a send can
/// carry a quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendReply {
    pub message_id: MessageId,
    pub quote: Option<QuoteSelection>,
    /// The chat the replied-to message lives in when it is not the chat
    /// being sent to (`inputMessageReplyToExternalMessage`); `None` for a
    /// same-chat reply (`inputMessageReplyToMessage`).
    pub source_chat: Option<ChatId>,
    /// The checklist task or poll option replied to.
    pub item: ReplyItem,
}

impl SendReply {
    pub fn with_item(mut self, item: ReplyItem) -> Self {
        self.item = item;
        self
    }
}

/// Slice G1: `reply_to` JSON for a send builder — delegates to
/// `input_message_reply_to_with_quote` so whole-message replies keep
/// the exact shape the old `input_message_reply_to` produced.
pub(crate) fn send_reply_value(reply_to: Option<&SendReply>) -> Value {
    let quote = reply_to.and_then(|reply| reply.quote.as_ref());
    let item = reply_to
        .map(|reply| &reply.item)
        .unwrap_or(&ReplyItem::Message);
    match reply_to.and_then(|reply| reply.source_chat.map(|chat| (chat, reply.message_id))) {
        Some((chat_id, message_id)) => {
            input_message_reply_to_external_item(chat_id, message_id, quote, item)
        }
        None => input_message_reply_to_item(reply_to.map(|reply| reply.message_id), quote, item),
    }
}

/// Reply to a message of another chat (TDLib 1.8.68, `schema/td_api.tl:3404`):
/// `inputMessageReplyToExternalMessage chat_id:int53 message_id:int53
/// quote:inputTextQuote checklist_task_id:int32 poll_option_id:string`.
/// Not supported in secret chats; the message must have
/// `messageProperties.can_be_replied_in_another_chat`.
pub fn input_message_reply_to_external(
    chat_id: ChatId,
    message_id: MessageId,
    quote: Option<&QuoteSelection>,
) -> Value {
    input_message_reply_to_external_item(chat_id, message_id, quote, &ReplyItem::Message)
}

/// [`input_message_reply_to_external`] pointing at a task or poll option.
pub fn input_message_reply_to_external_item(
    chat_id: ChatId,
    message_id: MessageId,
    quote: Option<&QuoteSelection>,
    item: &ReplyItem,
) -> Value {
    json!({
        "@type": "inputMessageReplyToExternalMessage",
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "quote": quote
            .map(input_text_quote_json)
            .unwrap_or(Value::Null),
        "checklist_task_id": item.task_id(),
        "poll_option_id": item.option_id()
    })
}

/// Slice G1: same-chat reply with an optional quote (TDLib 1.8.67,
/// `schema/td_api.tl:3086`):
/// `inputMessageReplyToMessage message_id:int53 quote:inputTextQuote
/// checklist_task_id:int32 poll_option_id:string = InputMessageReplyTo;`
/// `quote` is null for a whole-message reply.
pub fn input_message_reply_to_with_quote(
    message_id: Option<MessageId>,
    quote: Option<&QuoteSelection>,
) -> Value {
    input_message_reply_to_item(message_id, quote, &ReplyItem::Message)
}

/// [`input_message_reply_to_with_quote`] pointing at a task or poll option.
pub fn input_message_reply_to_item(
    message_id: Option<MessageId>,
    quote: Option<&QuoteSelection>,
    item: &ReplyItem,
) -> Value {
    match message_id {
        None => Value::Null,
        Some(id) => json!({
            "@type": "inputMessageReplyToMessage",
            "message_id": id.0,
            "quote": quote.map(input_text_quote_json).unwrap_or(Value::Null),
            "checklist_task_id": item.task_id(),
            "poll_option_id": item.option_id()
        }),
    }
}

/// `viewMessages` (TDLib 1.8.67). `source` is `messageSourceChatHistory`.
/// `force_read` marks the ids read even if `openChat` has not completed.
pub fn view_messages(
    extra: RequestId,
    chat_id: ChatId,
    message_ids: &[MessageId],
    source: &str,
    force_read: bool,
) -> String {
    json!({
        "@type": "viewMessages",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_ids": message_ids.iter().map(|id| id.0).collect::<Vec<_>>(),
        "source": { "@type": source },
        "force_read": force_read,
    })
    .to_string()
}

/// M1: `textEntity` JSON for a parsed composer entity (TDLib 1.8.67,
/// `schema/td_api.tl:5743`–`:5773` — `textEntityTypeBold`,
/// `textEntityTypeItalic`, `textEntityTypeUnderline`,
/// `textEntityTypeStrikethrough`, `textEntityTypeSpoiler`,
/// `textEntityTypeCode`, `textEntityTypePre` / `textEntityTypePreCode
/// language`, `textEntityTypeBlockQuote`, `textEntityTypeTextUrl url`).
/// Offsets/lengths are UTF-16 code units, per the schema.
pub fn format_entity_json(entity: &ComposerEntity) -> Value {
    let entity_type = match entity.kind {
        FormatKind::Bold => json!({"@type": "textEntityTypeBold"}),
        FormatKind::Italic => json!({"@type": "textEntityTypeItalic"}),
        FormatKind::Underline => json!({"@type": "textEntityTypeUnderline"}),
        FormatKind::Strikethrough => json!({"@type": "textEntityTypeStrikethrough"}),
        FormatKind::Code => json!({"@type": "textEntityTypeCode"}),
        FormatKind::Pre if entity.language.is_empty() => {
            json!({"@type": "textEntityTypePre"})
        }
        FormatKind::Pre => json!({
            "@type": "textEntityTypePreCode",
            "language": entity.language,
        }),
        FormatKind::Spoiler => json!({"@type": "textEntityTypeSpoiler"}),
        FormatKind::BlockQuote => json!({"@type": "textEntityTypeBlockQuote"}),
        FormatKind::TextUrl => json!({
            "@type": "textEntityTypeTextUrl",
            "url": entity.url,
        }),
        FormatKind::MentionName => json!({
            "@type": "textEntityTypeMentionName",
            "user_id": crate::composer::mention_user_id(&entity.url).unwrap_or_default(),
        }),
        // No `formatting_type`: shown as the reader's full date and time
        // (tdesktop sends empty `FormattedDateFlags`).
        FormatKind::DateTime => json!({
            "@type": "textEntityTypeDateTime",
            "unix_time": crate::composer::date_link_time(&entity.url).unwrap_or_default(),
            "formatting_type": null,
        }),
        FormatKind::CustomEmoji => json!({
            "@type": "textEntityTypeCustomEmoji",
            // int64 ids travel as strings.
            "custom_emoji_id": entity
                .url
                .strip_prefix("tg://emoji?id=")
                .unwrap_or_default(),
        }),
    };
    json!({
        "@type": "textEntity",
        "offset": entity.offset,
        "length": entity.length,
        "type": entity_type,
    })
}

/// A scheduled send's date as TDLib's `int32`: one past 2038 keeps the far
/// future (TDLib refuses it) instead of wrapping to a past date.
fn send_date(date: i64) -> i32 {
    i32::try_from(date).unwrap_or(if date < 0 { 0 } else { i32::MAX })
}

/// M1: `messageSendOptions` JSON (TDLib 1.8.67, `schema/td_api.tl:5934`).
/// `scheduling_state` is `messageSchedulingStateSendAtDate` (`:5902`) or
/// `messageSchedulingStateSendWhenOnline` (`:5905`); null otherwise.
pub fn message_send_options(options: &SendOptions) -> Value {
    let scheduling_state = match options.scheduling {
        ComposerScheduling::None => Value::Null,
        ComposerScheduling::SendAtDate {
            date,
            repeat_period,
        } => json!({
            "@type": "messageSchedulingStateSendAtDate",
            "send_date": send_date(date),
            "repeat_period": repeat_period.max(0),
        }),
        ComposerScheduling::SendWhenOnline => {
            json!({"@type": "messageSchedulingStateSendWhenOnline"})
        }
    };
    json!({
        "@type": "messageSendOptions",
        "suggested_post_info": options
            .suggested_post
            .map_or(Value::Null, |terms| terms.to_input_json()),
        "disable_notification": options.disable_notification,
        "from_background": false,
        "protect_content": false,
        "allow_paid_broadcast": false,
        "paid_message_star_count": options.paid_message_star_count,
        "update_order_of_installed_sticker_sets": options.update_order_of_installed_sticker_sets,
        "scheduling_state": scheduling_state,
        // int64 travels as a string.
        "effect_id": options.effect_id.max(0).to_string(),
        "sending_id": 0,
        "only_preview": false,
    })
}

/// `sendMessage` for the pinned 1.8.67 schema: typed `topic_id`, not `message_thread_id`.
/// Parity slice 4: posting into a forum topic passes
/// `topic_id = messageTopicForum{forum_topic_id}` (schema 1.8.67, lines
/// 12200 and 3004); a channel's direct messages admin answers in
/// `messageTopicDirectMessages`; `None` sends null (no topic).
pub(crate) fn message_topic_value(topic_id: Option<TopicId>) -> Value {
    topic_id.map_or(Value::Null, |topic| super::topic_id_json(&topic))
}

pub fn send_text(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    text: &str,
    reply_to: Option<SendReply>,
    options: &SendOptions,
) -> String {
    // M1: composer markup (`**bold**` etc.) becomes `textEntities` here,
    // so formatting genuinely reaches the wire on every text send.
    // M1 fix-up: secret chats strip `textEntityTypeBlockQuote` (schema:
    // unsupported there) — see `secret_chat_entities`.
    let (clean_text, entities) = if options.literal_text {
        (text.to_owned(), Vec::new())
    } else {
        parse_format_markup(text)
    };
    let entities = secret_chat_entities(entities, options.is_secret);
    let entities_json: Vec<Value> = entities.iter().map(format_entity_json).collect();
    // Phase S1: secret chats never get link previews (TGX default-off —
    // previews are generated on Telegram servers, which can't see E2E
    // content). `is_disabled: true` makes the default-off explicit on the
    // wire instead of relying on TDLib to skip it.
    let link_preview_options = link_preview_options_value(
        &LinkPreviewChoice {
            disabled: options.link_preview_disabled,
            above_text: options.link_preview_above_text,
            media: options.link_preview_media,
            link_index: options.link_preview_link,
            own_link: false,
        },
        text,
    );
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": message_send_options(options),
        "reply_markup": Value::Null,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": {
                "@type": "formattedText",
                "text": clean_text,
                "entities": entities_json
            },
            "link_preview_options": link_preview_options,
            // A menu command is not the draft, so it must not drop it.
            "clear_draft": !options.literal_text
        }
    })
    .to_string()
}

/// M2: `sendMessage` + `inputMessageRichMessage` (TDLib 1.8.67, line 6084).
/// `rich` is the `inputRichMessage` object built by
/// `quill::rich::input_rich_message`. Reply / scheduling / silent options
/// ride the same `sendMessage` envelope as text sends.
pub fn send_rich_message(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    rich: &Value,
    reply_to: Option<SendReply>,
    options: &SendOptions,
) -> String {
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": message_send_options(options),
        "reply_markup": Value::Null,
        "input_message_content": {
            "@type": "inputMessageRichMessage",
            "message": rich,
            "clear_draft": true
        }
    })
    .to_string()
}

/// MED4: `getWebPageInstantView` (TDLib 1.8.67, `schema/td_api.tl:14794`).
/// `only_local: false` — a network fetch is exactly what opening IV is
/// for. TDLib answers `webPageInstantView` or a 404 error when the page
/// has no Instant View (the caller falls back to the browser).
pub fn get_web_page_instant_view(extra: RequestId, url: &str) -> String {
    json!({
        "@type": "getWebPageInstantView",
        "@extra": extra.as_extra(),
        "url": url,
        "only_local": false,
    })
    .to_string()
}

/// MED4b: `getLinkPreview` (TDLib 1.8.67, `schema/td_api.tl:14792`) —
/// "Returns a link preview by the text of a message. Do not call this
/// function too often. Returns a 404 error if the text has no link
/// preview". TGX (`LinkPreview.loadLinkPreview`) passes the URL as the
/// text with null options; Quill does the same and debounces at the UI.
pub fn get_link_preview(extra: RequestId, url: &str) -> String {
    json!({
        "@type": "getLinkPreview",
        "@extra": extra.as_extra(),
        "text": {
            "@type": "formattedText",
            "text": url,
            "entities": []
        },
        "link_preview_options": Value::Null,
    })
    .to_string()
}

/// M2: `getFullRichMessage` (TDLib 1.8.67, line 11554) — fetch the full
/// blocks of a partially received `richMessage` (`is_full == false`).
pub fn get_full_rich_message(extra: RequestId, chat_id: ChatId, message_id: MessageId) -> String {
    json!({
        "@type": "getFullRichMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
    })
    .to_string()
}

/// Composer markup as a `formattedText`: the clean text and its entities,
/// never the markers.
fn markup_formatted_text(markup: &str) -> Value {
    let (text, entities) = parse_format_markup(markup);
    let entities: Vec<Value> = entities.iter().map(format_entity_json).collect();
    json!({ "@type": "formattedText", "text": text, "entities": entities })
}

/// Slice msg-richtext-ai-tools: `fixTextWithAi` (TDLib 1.8.67,
/// `schema/td_api.tl:12172`):
/// `fixTextWithAi text:formattedText = FixedText;`
/// The composer draft is markup; it goes out as text with its entities.
pub fn fix_text_with_ai(extra: RequestId, text: &str) -> String {
    json!({
        "@type": "fixTextWithAi",
        "@extra": extra.as_extra(),
        "text": markup_formatted_text(text),
    })
    .to_string()
}

/// Slice msg-richtext-ai-tools: `composeTextWithAi` (TDLib 1.8.67,
/// `schema/td_api.tl:12154`):
/// `composeTextWithAi text:formattedText translate_to_language_code:string
/// style_name:string add_emojis:Bool = FormattedText;`
pub fn compose_text_with_ai(
    extra: RequestId,
    text: &str,
    translate_to_language_code: &str,
    style_name: &str,
    add_emojis: bool,
) -> String {
    json!({
        "@type": "composeTextWithAi",
        "@extra": extra.as_extra(),
        "text": markup_formatted_text(text),
        "translate_to_language_code": translate_to_language_code,
        "style_name": style_name,
        "add_emojis": add_emojis,
    })
    .to_string()
}

/// Slice msg-richtext-ai-tools: `composeRichMessageWithAi` (TDLib 1.8.67,
/// `schema/td_api.tl:12162`):
/// `composeRichMessageWithAi message:inputRichMessage
/// translate_to_language_code:string style_name:string custom_prompt:string
/// add_emojis:Bool = RichMessage;`
/// `message` is the `inputRichMessage` object built by
/// `quill::rich::input_rich_message`.
pub fn compose_rich_message_with_ai(
    extra: RequestId,
    message: &Value,
    translate_to_language_code: &str,
    style_name: &str,
    custom_prompt: &str,
    add_emojis: bool,
) -> String {
    json!({
        "@type": "composeRichMessageWithAi",
        "@extra": extra.as_extra(),
        "message": message,
        "translate_to_language_code": translate_to_language_code,
        "style_name": style_name,
        "custom_prompt": custom_prompt,
        "add_emojis": add_emojis,
    })
    .to_string()
}

/// Slice msg-richtext-ai-tools: `createRichMessageWithAi` (TDLib 1.8.67,
/// `schema/td_api.tl:12168`):
/// `createRichMessageWithAi prompt:string language_code:string
/// add_emojis:Bool = RichMessage;`
pub fn create_rich_message_with_ai(
    extra: RequestId,
    prompt: &str,
    language_code: &str,
    add_emojis: bool,
) -> String {
    json!({
        "@type": "createRichMessageWithAi",
        "@extra": extra.as_extra(),
        "prompt": parse_format_markup(prompt).0,
        "language_code": language_code,
        "add_emojis": add_emojis,
    })
    .to_string()
}

/// Slice msg-richtext-ai-tools: `fixRichMessageWithAi` (TDLib 1.8.67,
/// `schema/td_api.tl:12176`):
/// `fixRichMessageWithAi message:inputRichMessage = RichMessage;`
/// `message` is the `inputRichMessage` object built by
/// `quill::rich::input_rich_message`.
pub fn fix_rich_message_with_ai(extra: RequestId, message: &Value) -> String {
    json!({
        "@type": "fixRichMessageWithAi",
        "@extra": extra.as_extra(),
        "message": message,
    })
    .to_string()
}

pub(crate) fn formatted_caption(caption: &str, strip_blockquote: bool) -> Value {
    // M1 fix-up: captions get the same markup→entities treatment as
    // message text (the toolbar is always visible above the composer,
    // including with attachments pending, so `**bold**` in a caption
    // must not go out literal).
    let (clean_text, entities) = parse_format_markup(caption);
    let entities = secret_chat_entities(entities, strip_blockquote);
    let entities_json: Vec<Value> = entities.iter().map(format_entity_json).collect();
    json!({
        "@type": "formattedText",
        "text": clean_text,
        "entities": entities_json
    })
}

/// M1 fix-up: `textEntityTypeBlockQuote` is not supported in secret chats
/// (schema 1.8.67) — strip it driver-side instead of letting TDLib drop
/// it (S1's layer-based gating philosophy).
fn secret_chat_entities(
    entities: Vec<ComposerEntity>,
    strip_blockquote: bool,
) -> Vec<ComposerEntity> {
    if strip_blockquote {
        entities
            .into_iter()
            .filter(|e| e.kind != FormatKind::BlockQuote)
            .collect()
    } else {
        entities
    }
}

/// Phase B3: self-destruct choice for `inputMessagePhoto` /
/// `inputMessageVideo` (TDLib 1.8.67, `schema/td_api.tl:6117` /
/// `:6128` — "private chats only"). TDLib validates the choice at runtime
/// (`MessageSelfDestructType::get_message_self_destruct_type`): the timer
/// must be 1–60 seconds (`MAX_PRIVATE_MESSAGE_TTL = 60`), and any non-empty
/// choice in a non-`DialogType::User` chat fails with 400 "Messages can
/// self-destruct only in private chats" — secret chats included. The driver
/// therefore strips the choice for every non-`chatTypePrivate` chat
/// (defense in depth; the composer picker is gated the same way).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfDestructSend {
    /// `messageSelfDestructTypeTimer` (schema 1.8.67 line 5915).
    Timer(i32),
    /// `messageSelfDestructTypeImmediately` (schema 1.8.67 line 5918) —
    /// view once, destroyed after being closed.
    Immediately,
}

/// `MessageSelfDestructType` JSON for an `inputMessage*` `self_destruct_type`
/// field. `None` is JSON null (schema: "pass null if none").
pub(crate) fn self_destruct_type_value(choice: Option<SelfDestructSend>) -> Value {
    match choice {
        None => Value::Null,
        Some(SelfDestructSend::Timer(secs)) => json!({
            "@type": "messageSelfDestructTypeTimer",
            "self_destruct_time": secs
        }),
        Some(SelfDestructSend::Immediately) => json!({
            "@type": "messageSelfDestructTypeImmediately"
        }),
    }
}

/// `linkPreviewOptions` for a text send or edit (TDLib 1.8.67,
/// `schema/td_api.tl:2544`). Null when nothing was chosen. The force flags
/// are ignored unless the URL is explicitly specified, so the chosen link
/// rides along (TGX sets `options.url` when forcing; tdesktop's "choose
/// link" pins the same field).
pub fn link_preview_options_value(choice: &LinkPreviewChoice, text: &str) -> Value {
    if choice.disabled {
        json!({
            "@type": "linkPreviewOptions",
            "is_disabled": true,
            "url": "",
            "force_small_media": false,
            "force_large_media": false,
            "show_above_text": false,
        })
    } else if choice.above_text
        || !matches!(choice.media, PreviewMediaSize::Auto)
        || choice.link_index > 0
    {
        preview_options(choice, &choice.chosen_url(text))
    } else {
        Value::Null
    }
}

/// `linkPreviewOptions` with a preview of `url`.
fn preview_options(choice: &LinkPreviewChoice, url: &str) -> Value {
    json!({
        "@type": "linkPreviewOptions",
        "is_disabled": false,
        "url": url,
        "force_small_media": matches!(choice.media, PreviewMediaSize::ForceSmall),
        "force_large_media": matches!(choice.media, PreviewMediaSize::ForceLarge),
        "show_above_text": choice.above_text,
    })
}

/// `editMessageLiveLocation chat_id message_id reply_markup location:liveLocation`
/// (schema/td_api.tl). A null `location` stops the live location: the
/// message keeps its last position and its `expires_in` drops to 0.
/// `reply_markup` is bots-only, so it stays null.
pub fn stop_live_location(extra: RequestId, chat_id: ChatId, message_id: MessageId) -> String {
    json!({
        "@type": "editMessageLiveLocation",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "reply_markup": Value::Null,
        "location": Value::Null,
    })
    .to_string()
}

/// `editMessageText` (TDLib 1.8.67). `reply_markup` null — bots only.
/// `input_message_content` must be `inputMessageText` (or `inputMessageRichMessage`).
/// `own_url` is the link the message's preview was asked for, when the edit
/// keeps it; otherwise `preview` picks one from the text.
pub fn edit_message_text(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    text: impl Into<FormattedText>,
    strip_blockquote: bool,
    preview: &LinkPreviewChoice,
    own_url: Option<&str>,
) -> String {
    // Secret chats have no quote entities, as on sends.
    let text = text.into();
    let options = match own_url {
        Some(url) if !preview.disabled => preview_options(preview, url),
        _ => link_preview_options_value(preview, &text.text),
    };
    json!({
        "@type": "editMessageText",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "reply_markup": Value::Null,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": text.to_json(strip_blockquote),
            "link_preview_options": options,
            "clear_draft": false
        }
    })
    .to_string()
}

/// `editMessageCaption` (TDLib 1.8.67). Caption-only media edit.
/// `show_caption_above_media` is false unless the original already inverted it.
pub fn edit_message_caption(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    caption: impl Into<FormattedText>,
    show_caption_above_media: bool,
    strip_blockquote: bool,
) -> String {
    json!({
        "@type": "editMessageCaption",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "reply_markup": Value::Null,
        "caption": caption.into().to_json(strip_blockquote),
        "show_caption_above_media": show_caption_above_media
    })
    .to_string()
}

/// `deleteMessages` (TDLib 1.8.67). `revoke` true = delete for all members
/// (tdesktop `DeleteMessagesBox` / Unigram `DeleteMessagesPopup` default for
/// own outgoing that `can_be_deleted_for_all_users`). Always true in
/// supergroups, channels, and secret chats per schema.
pub fn delete_messages(
    extra: RequestId,
    chat_id: ChatId,
    message_ids: &[MessageId],
    revoke: bool,
) -> String {
    json!({
        "@type": "deleteMessages",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_ids": message_ids.iter().map(|id| id.0).collect::<Vec<_>>(),
        "revoke": revoke
    })
    .to_string()
}

/// `forwardMessages` (TDLib 1.8.67, `schema/td_api.tl:12237` —
/// `forwardMessages chat_id topic_id from_chat_id message_ids options
/// send_copy remove_caption`). `send_copy` true drops the "Forwarded from"
/// attribution (TGX "Hide sender name"); `remove_caption` strips captions
/// on the copies (ignored unless `send_copy` is true). `topic_id` /
/// `options` null. Ids must already be strictly increasing (≤ 100).
pub fn forward_messages(
    extra: RequestId,
    chat_id: ChatId,
    from_chat_id: ChatId,
    message_ids: &[MessageId],
    send_copy: bool,
    remove_caption: bool,
) -> String {
    forward_messages_with_options(
        extra,
        chat_id,
        from_chat_id,
        message_ids,
        send_copy,
        remove_caption,
        &SendOptions::default(),
    )
}

/// `forwardMessages` with the share box's send options: `disable_notification`
/// ("Send without sound") and `scheduling_state` ("Schedule") ride
/// `messageSendOptions` (`schema/td_api.tl:5934`). Default options send
/// `options: null`, the plain forward.
pub fn forward_messages_with_options(
    extra: RequestId,
    chat_id: ChatId,
    from_chat_id: ChatId,
    message_ids: &[MessageId],
    send_copy: bool,
    remove_caption: bool,
    options: &SendOptions,
) -> String {
    forward_messages_to_topic(
        extra,
        (chat_id, None),
        from_chat_id,
        message_ids,
        send_copy,
        remove_caption,
        options,
    )
}

/// `forwardMessages` into a forum topic of `target.0`
/// (`topic_id = messageTopicForum{forum_topic_id}`, `target.1`); `None`
/// forwards to the chat itself (the General topic of a forum).
pub fn forward_messages_to_topic(
    extra: RequestId,
    target: (ChatId, Option<i32>),
    from_chat_id: ChatId,
    message_ids: &[MessageId],
    send_copy: bool,
    remove_caption: bool,
    options: &SendOptions,
) -> String {
    let (chat_id, topic_id) = target;
    // TDLib takes a repeat period only when one message is forwarded.
    let options = &SendOptions {
        scheduling: if message_ids.len() == 1 {
            options.scheduling
        } else {
            options.scheduling.repeating(0)
        },
        ..*options
    };
    let plain = !options.disable_notification && options.scheduling == ComposerScheduling::None;
    json!({
        "@type": "forwardMessages",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id.map(TopicId::forum)),
        "from_chat_id": from_chat_id.0,
        "message_ids": message_ids.iter().map(|id| id.0).collect::<Vec<_>>(),
        "options": if plain { Value::Null } else { message_send_options(options) },
        "send_copy": send_copy,
        "remove_caption": remove_caption && send_copy
    })
    .to_string()
}

/// M1: `unpinAllChatMessages` (TDLib 1.8.67, `schema/td_api.tl:13565` —
/// `unpinAllChatMessages chat_id:int53 = Ok;`).
pub fn unpin_all_chat_messages(extra: RequestId, chat_id: ChatId) -> String {
    json!({
        "@type": "unpinAllChatMessages",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
    })
    .to_string()
}

/// `readAllChatMentions` / `readAllChatReactions` (`schema/td_api.tl:13302,
/// 13305` — `… chat_id:int53 = Ok;`): the corner buttons' "Mark all as read".
pub fn read_all_chat_markers(extra: RequestId, chat_id: ChatId, reactions: bool) -> String {
    json!({
        "@type": if reactions { "readAllChatReactions" } else { "readAllChatMentions" },
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
    })
    .to_string()
}

/// M1: `getMessageLink` (TDLib 1.8.67, `schema/td_api.tl:12064` —
/// `getMessageLink chat_id message_id media_timestamp checklist_task_id
/// poll_option_id for_album in_message_thread = MessageLink`). Plain
/// message link: no timestamp / album / thread.
/// `getRepliedMessage chat_id:int53 message_id:int53 = Message` (TDLib
/// 1.8.67, `schema/td_api.tl:11542`): the message that `message_id` (a
/// message of `chat_id`) replies to, including replies to other chats.
pub fn get_replied_message(extra: RequestId, chat_id: ChatId, message_id: MessageId) -> String {
    json!({
        "@type": "getRepliedMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
    })
    .to_string()
}

pub fn get_message_link(extra: RequestId, chat_id: ChatId, message_id: MessageId) -> String {
    json!({
        "@type": "getMessageLink",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "media_timestamp": 0,
        "checklist_task_id": 0,
        "poll_option_id": "",
        "for_album": false,
        "in_message_thread": false,
    })
    .to_string()
}

/// `setMessageFactCheck chat_id message_id text:formattedText = Ok`; an
/// empty text removes the fact check (`text: null`). Only for messages whose
/// `messageProperties.can_set_fact_check` is true.
pub fn set_message_fact_check(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    text: &str,
) -> String {
    // The field's markup, as any composed text: bold, italic and links are
    // what a fact check carries.
    let (text, entities) = parse_format_markup(text.trim());
    let entities: Vec<Value> = entities.iter().map(format_entity_json).collect();
    json!({
        "@type": "setMessageFactCheck",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "text": if text.is_empty() {
            serde_json::Value::Null
        } else {
            json!({ "@type": "formattedText", "text": text, "entities": entities })
        },
    })
    .to_string()
}

/// M1 fix-up: `getMessageProperties` (TDLib 1.8.67,
/// `schema/td_api.tl:11557`). "Share link" sends this first so the
/// driver can gate `getMessageLink` on `messageProperties.can_get_link`
/// (schema line 12056) instead of letting it silently 400.
pub fn get_message_properties(extra: RequestId, chat_id: ChatId, message_id: MessageId) -> String {
    json!({
        "@type": "getMessageProperties",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
    })
    .to_string()
}

/// M1: `resendMessages` (TDLib 1.8.67, `schema/td_api.tl:12251` —
/// `resendMessages chat_id message_ids quote paid_message_star_count =
/// Messages;`). Re-sends messages that failed to send (`message.can_retry`,
/// schema line 3038); `quote` null keeps the original reply context.
pub fn resend_messages(extra: RequestId, chat_id: ChatId, message_ids: &[MessageId]) -> String {
    json!({
        "@type": "resendMessages",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_ids": message_ids.iter().map(|id| id.0).collect::<Vec<_>>(),
        "quote": Value::Null,
        "paid_message_star_count": 0,
    })
    .to_string()
}

/// M1: `getChatScheduledMessages` (TDLib 1.8.67, `schema/td_api.tl:12000` —
/// `getChatScheduledMessages chat_id:int53 = Messages;`).
pub fn get_chat_scheduled_messages(extra: RequestId, chat_id: ChatId) -> String {
    json!({
        "@type": "getChatScheduledMessages",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
    })
    .to_string()
}

/// `editMessageSchedulingState chat_id message_id scheduling_state`
/// (TDLib 1.8.67): moves a scheduled message to a new send time. A null
/// state sends the message immediately ("Send now"); tdesktop's
/// `Api::SendOptions` does the same through `sendScheduledMessages`.
pub fn edit_message_scheduling_state(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    scheduling: ComposerScheduling,
) -> String {
    let scheduling_state = match scheduling {
        ComposerScheduling::None => Value::Null,
        ComposerScheduling::SendAtDate { date, .. } => json!({
            "@type": "messageSchedulingStateSendAtDate",
            "send_date": send_date(date),
            "repeat_period": 0,
        }),
        ComposerScheduling::SendWhenOnline => {
            json!({"@type": "messageSchedulingStateSendWhenOnline"})
        }
    };
    json!({
        "@type": "editMessageSchedulingState",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "scheduling_state": scheduling_state,
    })
    .to_string()
}

/// `reactionTypeEmoji` (TDLib 1.8.67). Paid reactions stay out —
///
/// `setStoryReaction` can't set them (schema comment, `td_api.tl:13809`).
/// `getMessageAvailableReactions chat_id message_id row_size` — the
/// reactions a message's picker may offer (`availableReactions`).
pub fn get_message_available_reactions(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    row_size: i32,
) -> String {
    json!({
        "@type": "getMessageAvailableReactions",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "row_size": row_size,
    })
    .to_string()
}

/// `addMessageReaction` / `removeMessageReaction` with an already-built
/// `ReactionType` value (emoji or custom emoji).
pub fn set_message_reaction(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    reaction_type: Value,
    add: bool,
) -> String {
    if add {
        json!({
            "@type": "addMessageReaction",
            "@extra": extra.as_extra(),
            "chat_id": chat_id.0,
            "message_id": message_id.0,
            "reaction_type": reaction_type,
            "is_big": false,
            "update_recent_reactions": true,
        })
    } else {
        json!({
            "@type": "removeMessageReaction",
            "@extra": extra.as_extra(),
            "chat_id": chat_id.0,
            "message_id": message_id.0,
            "reaction_type": reaction_type,
        })
    }
    .to_string()
}

pub fn reaction_type_emoji(emoji: &str) -> Value {
    json!({
        "@type": "reactionTypeEmoji",
        "emoji": emoji
    })
}

/// Phase 9.2+: `reactionTypeCustomEmoji` (TDLib 1.8.67,
/// `schema/td_api.tl:2918`) — int64 ids serialize as JSON strings, like
/// every other int53/int64 field in these builders.
pub fn reaction_type_custom_emoji(custom_emoji_id: i64) -> Value {
    json!({
        "@type": "reactionTypeCustomEmoji",
        "custom_emoji_id": custom_emoji_id.to_string()
    })
}

mod add_message_reaction;
mod ai_compose;
mod link_at;
mod plain;
mod quote;
mod view_metrics;
#[allow(unused_imports)]
pub use add_message_reaction::*;
pub use ai_compose::*;
#[allow(unused_imports)]
pub use link_at::*;
pub use quote::input_text_quote_json;
pub use view_metrics::*;
