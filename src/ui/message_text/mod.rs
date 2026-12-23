//! message text rendering: rich text, entities, link previews, reply strips.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::demo::{demo_file_json, demo_thumb_png_path};
use super::message_media::{file_is_downloading, photo_display_path};
use super::message_payments::inline_keyboard_button;
use super::pressable::PressableDiv;
use super::selectable_text::CopyBreaks;
use super::sticker_player::StickerView;
use super::*;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, FileId, MessageId};
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::rich::RichBlock;
use quill::state::{OutboxReceiptView, Session, message_time_hhmm};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{MessageContent, ParsedFile};
use quill::text::{
    TextEntity, TextEntityKind, TextRun, collapsed_quote_len, quote_collapses, styled_runs,
    utf8_to_utf16_offset,
};
pub(in crate::ui) use rich_text_reserving::rich_text_full_width;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use synthetic::MessageChrome;
/// Slice G1: public username editor (`setSupergroupUsername`, schema
/// 1.8.67, line 15136). Empty clears the username.
/// Slice G1: coarse client-side emoji check for custom titles
/// (`setChatMemberTag` rejects emoji, schema 1.8.67 line 13597). The
/// server is authoritative; this only gives a friendlier error before
/// the request goes out.
pub(super) fn looks_like_emoji(c: char) -> bool {
    matches!(
        c as u32,
        0x200D | 0xFE00..=0xFE0F | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x25A0..=0x25FF
            | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x1F000..=0x1FAFF
    )
}

pub(super) fn apply_ready_link_preview(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let thumb = demo_file_json(41, &demo_thumb_png_path(), true);
    // Long enough to wrap, so hovering it shows the underline on each row.
    let url = "https://example.com/stories/2026/10/a-short-story-about-links-that-wrap/";
    let body = format!("see {url}");
    let url_at = body.find("https").unwrap_or(0);
    let url_len = url.len();
    let text_json = serde_json::to_string(&body).unwrap_or_default();
    let json = format!(
        r#"{{"@type":"updateMessageContent","chat_id":11,"message_id":101,"new_content":{{"@type":"messageText","text":{{"@type":"formattedText","text":{text_json},"entities":[{{"@type":"textEntity","offset":{url_at},"length":{url_len},"type":{{"@type":"textEntityTypeUrl"}}}}]}},"link_preview":{{"@type":"linkPreview","url":"https://example.com/story","display_url":"example.com","site_name":"Example","title":"A short story","description":{{"@type":"formattedText","text":"Telegram-style link preview for a private chat.","entities":[]}},"author":"","type":{{"@type":"linkPreviewTypeArticle","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"m","photo":{thumb},"width":90,"height":90,"progressive_sizes":[]}}]}}}},"has_large_media":true,"show_large_media":false,"show_media_above_description":false,"skip_confirmation":true,"show_above_text":false,"instant_view_version":0}},"link_preview_options":null}}}}"#
    );
    if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
        session.apply(owned);
    }
}

/// `ReadyTextEntities` fixture (Phase 4.1): open a dedicated "Demo entities"
/// chat (id 14) holding a `messageText` with mixed entities
/// (bold/italic/underline/strikethrough/spoiler/code/preCode with a `rust`
/// language, incl. a nested bold-inside-italic run) plus a `messagePhoto`
/// whose caption carries bold + link entities — all through the normal
/// reducer, no live Telegram. Offsets are computed in UTF-16 code units via
/// the same helper the parser uses.
pub(super) fn apply_ready_text_entities(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let thumb = demo_file_json(51, &demo_thumb_png_path(), true);
    // A dedicated chat keeps the screenshot focused: just the two fixture
    // messages, both visible without scrolling.
    let chat_id = 14;
    let chat_json = format!(
        r#"{{"@type":"updateNewChat","chat":{{"id":{chat_id},"title":"Demo entities","type":{{"@type":"chatTypePrivate","user_id":{chat_id}}},"unread_count":0}}}}"#
    );
    let position_json = format!(
        r#"{{"@type":"updateChatPosition","chat_id":{chat_id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"50","is_pinned":false}}}}"#
    );
    for json in [chat_json, position_json] {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
    session.open_chat(ChatId(chat_id));

    let body = "Bold italic bolditalic underline strike secret code https://example.com\nfn demo() {\n  42\n}";
    let span = |text: &str, needle: &str| -> (i32, i32) {
        let start = text.find(needle).unwrap_or(0);
        let utf16_start = utf8_to_utf16_offset(text, start).unwrap_or(0);
        let utf16_end = utf8_to_utf16_offset(text, start + needle.len()).unwrap_or(0);
        (utf16_start, utf16_end - utf16_start)
    };
    let ent = |text: &str, needle: &str, type_json: &str| -> String {
        let (offset, length) = span(text, needle);
        format!(
            r#"{{"@type":"textEntity","offset":{offset},"length":{length},"type":{type_json}}}"#
        )
    };
    let bold = r#"{"@type":"textEntityTypeBold"}"#;
    let entities = [
        ent(body, tr(keys::Q_MISC_BOLD), bold),
        ent(body, "italic", r#"{"@type":"textEntityTypeItalic"}"#),
        // Nested: bold inside italic renders bold italic.
        ent(body, "bolditalic", bold),
        ent(body, "bolditalic", r#"{"@type":"textEntityTypeItalic"}"#),
        ent(body, "underline", r#"{"@type":"textEntityTypeUnderline"}"#),
        ent(body, "strike", r#"{"@type":"textEntityTypeStrikethrough"}"#),
        ent(body, "secret", r#"{"@type":"textEntityTypeSpoiler"}"#),
        ent(body, "code", r#"{"@type":"textEntityTypeCode"}"#),
        ent(
            body,
            "https://example.com",
            r#"{"@type":"textEntityTypeUrl"}"#,
        ),
        ent(
            body,
            "fn demo() {\n  42\n}",
            r#"{"@type":"textEntityTypePreCode","language":"rust"}"#,
        ),
    ]
    .join(",");
    let text_json = serde_json::to_string(body).unwrap_or_default();
    let text_message = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":104,"chat_id":14,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":{text_json},"entities":[{entities}]}}}}}}}}"#
    );

    let caption = "A captioned photo: bold caption and a link https://example.com/pic";
    let caption_entities = [
        ent(caption, tr(keys::Q_MISC_BOLD_CAPTION), bold),
        ent(
            caption,
            "https://example.com/pic",
            r#"{"@type":"textEntityTypeUrl"}"#,
        ),
    ]
    .join(",");
    let caption_json = serde_json::to_string(caption).unwrap_or_default();
    let photo_message = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":105,"chat_id":14,"is_outgoing":false,"content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{thumb},"width":240,"height":160,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":{caption_json},"entities":[{caption_entities}]}},"has_spoiler":false,"is_secret":false}}}}}}"#
    );

    // Every interactive entity: mention, mention-name, hashtag, cashtag,
    // command, email, phone, card, media timestamp, a hidden text link, a
    // look-alike domain, a bare domain, a date, and an RTL line with a
    // mention.
    let links = "Ping @durov and Ann #news $TON /start\nwrite hello@example.com or call +1 555 010 0199\ncard 4111 1111 1111 1111, jump to 1:30\nread the docs or visit https://\u{430}pple.com/login or example.com/path\nשלום @durov מה נשמע";
    let link_entities = [
        ent(links, "@durov", r#"{"@type":"textEntityTypeMention"}"#),
        ent(
            links,
            tr(keys::Q_MISC_ANN),
            r#"{"@type":"textEntityTypeMentionName","user_id":14}"#,
        ),
        ent(links, "#news", r#"{"@type":"textEntityTypeHashtag"}"#),
        ent(
            links,
            tr(keys::Q_MISC_TON),
            r#"{"@type":"textEntityTypeCashtag"}"#,
        ),
        ent(links, "/start", r#"{"@type":"textEntityTypeBotCommand"}"#),
        ent(
            links,
            tr(keys::Q_MISC_HELLO_EXAMPLE_COM),
            r#"{"@type":"textEntityTypeEmailAddress"}"#,
        ),
        ent(
            links,
            "+1 555 010 0199",
            r#"{"@type":"textEntityTypePhoneNumber"}"#,
        ),
        ent(
            links,
            "4111 1111 1111 1111",
            r#"{"@type":"textEntityTypeBankCardNumber"}"#,
        ),
        ent(
            links,
            "1:30",
            r#"{"@type":"textEntityTypeMediaTimestamp","media_timestamp":90}"#,
        ),
        ent(
            links,
            tr(keys::Q_MISC_THE_DOCS),
            r#"{"@type":"textEntityTypeTextUrl","url":"https://docs.example.org/guide"}"#,
        ),
        ent(
            links,
            "https://\u{430}pple.com/login",
            r#"{"@type":"textEntityTypeUrl"}"#,
        ),
        ent(
            links,
            "example.com/path",
            r#"{"@type":"textEntityTypeUrl"}"#,
        ),
    ]
    .join(",");
    let links_json = serde_json::to_string(links).unwrap_or_default();
    let links_message = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":106,"chat_id":14,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":{links_json},"entities":[{link_entities}]}}}}}}}}"#
    );

    for json in [text_message, photo_message, links_message] {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

/// MED4: `show_caption_above_media` (TDLib 1.8.67, `schema/td_api.tl:6117`
/// photo / `:6128` video / animation). Documents / audio / voice notes
/// have no such field — their captions always render below.
pub(super) fn caption_above_media(content: &MessageContent) -> bool {
    match content {
        MessageContent::Photo(photo) => photo.show_caption_above_media,
        MessageContent::Video(video) => video.show_caption_above_media,
        MessageContent::Animation(animation) => animation.show_caption_above_media,
        MessageContent::Widget(widget) => widget.show_caption_above_media,
        _ => false,
    }
}

/// kit Phase 4: in-bubble footer — `HH:MM` plus the outgoing delivery
/// state as Telegram Desktop draws it: a clock while sending, one check
/// when sent, the joined double check when read. Incoming rows show just
/// the time. `None` when the message carries no date (nothing to stamp) —
/// the footer hides instead of inventing a time.
pub(super) fn message_footer(
    date: i32,
    delivery: DeliveryView,
    drag: Option<quill::forward_drag::ForwardDrag>,
) -> Option<AnyElement> {
    use gpui_kit::assets::IconName;
    let time = message_time_hhmm(date)?;
    let mark = match delivery {
        DeliveryView::Sending => Some(IconName::Clock),
        DeliveryView::Read => Some(IconName::CheckCheck),
        DeliveryView::Sent => Some(IconName::Check),
        DeliveryView::Incoming => None,
    };
    let status = match delivery {
        DeliveryView::Sending => "sending",
        DeliveryView::Read => "read",
        DeliveryView::Sent => "sent",
        DeliveryView::Incoming => "",
    };
    let outgoing = delivery.is_outgoing();
    let accessible = format!("{time} {status}");
    let footer = div()
        .id("message-time")
        .debug_selector(|| "message-footer-time".into())
        .role(Role::Label)
        .aria_label(accessible)
        .flex()
        .items_center()
        .gap(px(3.))
        .text_xs()
        .opacity(footer_alpha(outgoing))
        .child(time)
        .when_some(mark, |this, icon| {
            this.child(Icon::new(icon).size(px(14.)).flex_none())
        });
    // Pressing the time and moving picks the message up for a chat row.
    Some(crate::ui::forward_drag_source::draggable(footer, drag).into_any_element())
}

/// Where an outgoing message stands as the footer draws it (a view derived
/// from the message each time, never stored): one value for
/// what was a `pending` flag beside the server's receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeliveryView {
    /// Incoming, or an outgoing message with no receipt yet.
    Incoming,
    /// Not yet accepted by the server.
    Sending,
    /// Reached the server.
    Sent,
    /// The peer has read it.
    Read,
}

impl DeliveryView {
    /// A message still pending is sending whatever its receipt says.
    pub(super) fn of(pending: bool, receipt: OutboxReceiptView) -> Self {
        if pending {
            return Self::Sending;
        }
        match receipt {
            OutboxReceiptView::Read => Self::Read,
            OutboxReceiptView::Sent => Self::Sent,
            OutboxReceiptView::None => Self::Incoming,
        }
    }

    pub(super) fn is_outgoing(self) -> bool {
        self != Self::Incoming
    }
}

/// What the in-bubble footer shows besides the time and the receipt.
#[derive(Clone)]
pub(super) struct FooterMeta {
    pub(super) date: i32,
    pub(super) delivery: DeliveryView,
    pub(super) views: Option<i32>,
    pub(super) signature: Option<String>,
    /// "edited" before the time (`lng_edited`).
    pub(super) edited: bool,
    /// The pin glyph of a pinned message.
    pub(super) pinned: bool,
    /// "imported" before the time (`lng_imported`).
    pub(super) imported: bool,
    /// Hover text with the full sent / edited / original dates.
    pub(super) tooltip: Option<String>,
    /// The badge of a message sent with an effect, at the left end.
    pub(super) effect: Option<super::message_effect_badge::FooterEffect>,
    /// What pressing the time and moving carries to a chat row.
    pub(super) forward_drag: Option<quill::forward_drag::ForwardDrag>,
}

/// The time footer of a message: author signature, pin, view count (eye
/// icon), "edited" / "imported" and the time/receipt, on one row.
pub(super) fn message_footer_meta(meta: &FooterMeta) -> Option<AnyElement> {
    let time = message_footer(meta.date, meta.delivery, meta.forward_drag.clone());
    if meta.plain() {
        return time;
    }
    let tooltip = meta.tooltip.clone();
    let alpha = footer_alpha(meta.delivery.is_outgoing());
    let label = if meta.imported {
        Some(tr(keys::IMPORTED))
    } else if meta.edited {
        Some(tr(keys::Q_MEDIA_EDITED))
    } else {
        None
    };
    Some(
        div()
            .id("message-footer")
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .when_some(tooltip, |this, text| {
                this.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                })
            })
            .children(meta.effect.as_ref().map(super::message_effect_badge::badge))
            .when_some(meta.signature.clone(), |this, signature| {
                this.child(
                    div()
                        .opacity(alpha)
                        .max_w(px(200.))
                        .truncate()
                        .child(signature),
                )
            })
            .when(meta.pinned, |this| {
                this.child(
                    div()
                        .id("message-pinned")
                        .role(Role::Label)
                        .aria_label(tr(keys::PINNED_MESSAGE))
                        .opacity(alpha)
                        .child(Icon::new(gpui_kit::assets::IconName::Pin).size(px(12.))),
                )
            })
            .when_some(meta.views, |this, views| {
                this.child(
                    div()
                        .id("message-views")
                        .role(Role::Label)
                        .aria_label(format!(
                            "{} views",
                            super::statistics::format_view_count(views)
                        ))
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .opacity(alpha)
                        .child(Icon::new(gpui_kit::assets::IconName::Eye).size(px(12.)))
                        .child(super::statistics::format_view_count(views)),
                )
            })
            .when_some(label, |this, label| {
                this.child(div().opacity(alpha).child(label))
            })
            .children(time)
            .into_any_element(),
    )
}

/// kit Phase 4: kit `Avatar` — photo when available, otherwise the kit's
/// initials + theme fallback colors. Shared by the message avatar slot
/// and the `initials_avatar` / `chat_avatar` helpers below.
pub(super) fn kit_avatar_element(
    name: &str,
    photo: Option<&std::path::Path>,
    size: Pixels,
) -> AnyElement {
    if let Some(path) = photo {
        return Avatar::new()
            .name(name)
            .with_size(size)
            // Decoded at the drawn size, not the file's (`image_budget`).
            .src(super::image_budget::sized_image(
                super::image_budget::SizedSource::Path(std::sync::Arc::from(path)),
                size,
            ))
            .into_any_element();
    }
    initials_circle(name, size)
}

/// Initials fallback avatar. The kit's own fallback sizes its text box
/// (not its font) for custom sizes, which leaves the initials small and
/// off-center; this draws the same identity colors (12 OkLCH hues keyed
/// by the initials, as gpui-kit does) with centered initials at ~40% of
/// the avatar size.
fn initials_circle(name: &str, size: Pixels) -> AnyElement {
    let initials = avatar_initials(name);
    let hue = (gpui_kit::hash(&SharedString::from(initials.clone())) % 12) as f32 * 30.;
    let (background, foreground) = if crate::ui::chat_theme::is_dark_palette() {
        (
            gpui_kit::component::oklch(0.30, 0.05, hue),
            gpui_kit::component::oklch(0.82, 0.11, hue),
        )
    } else {
        (
            gpui_kit::component::oklch(0.93, 0.05, hue),
            gpui_kit::component::oklch(0.48, 0.14, hue),
        )
    };
    div()
        .size(size)
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(background)
        .text_color(foreground)
        .text_size(size * 0.4)
        .line_height(size * 0.4)
        .font_semibold()
        .child(initials)
        .into_any_element()
}

/// One word's initial. On Windows a flag is taken whole
/// (docs/decisions/windows-flags.md).
fn initial(word: &str) -> &str {
    #[cfg(target_os = "windows")]
    return quill_flag_font::initial(word);
    #[cfg(not(target_os = "windows"))]
    word.get(..word.chars().next().map_or(0, char::len_utf8))
        .unwrap_or_default()
}

/// Up to two initials: first letters of the first two words, or the first
/// two characters of a single word (gpui-kit's rule), uppercased.
pub(in crate::ui) fn avatar_initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let initials: String = words.iter().take(2).map(|word| initial(word)).collect();
    initials.to_uppercase()
}

/// kit Phase 4: builds the shared kit-shell chrome (sender header /
/// avatar slot / footer) from row inputs.
pub(super) fn message_chrome(
    sender: Option<super::history_row::SenderLabel>,
    receipt: OutboxReceiptView,
    sender_avatar: Option<super::history_row::SenderAvatar>,
    date: i32,
    pending: bool,
) -> MessageChrome {
    MessageChrome {
        sender_color: sender
            .as_ref()
            .and_then(|label| label.accent)
            .map(super::chat_theme::peer_name_color),
        sender_status: None,
        sender: sender.map(|label| SharedString::from(label.name)),
        // An empty name is a spacer: a row inside a sender run keeps the
        // avatar column so bubbles stay aligned.
        avatar: sender_avatar.map(|avatar| {
            if avatar.name.is_empty() {
                div().size(px(32.)).flex_none().into_any_element()
            } else {
                super::userpic_videos::UserpicFrame::over(
                    avatar.video.as_ref(),
                    kit_avatar_element(&avatar.name, avatar.photo.as_deref(), px(32.)),
                    32.,
                )
            }
        }),
        footer: message_footer(date, DeliveryView::of(pending, receipt), None),
        footer_inline: false,
        footer_overlay: false,
        footer_rebuild: None,
        media_led: false,
        bubbleless: false,
        actions: None,
        actions_span: px(34.),
        bottom_bar: None,
        media_width: None,
        max_width: None,
    }
}

/// Monospace family for `code` / `pre` entity runs (Phase 4.1). macOS has
/// no generic `monospace` alias, so name its system face; elsewhere the
/// generic family resolves through the platform font stack.
#[cfg(target_os = "macos")]
pub(super) const MONO_FONT: &str = "Menlo";
#[cfg(target_os = "windows")]
pub(super) const MONO_FONT: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) const MONO_FONT: &str = "monospace";

/// Custom emoji ids in `entities` → downloaded sticker image paths, via the
/// EmojiPanel's `getCustomEmojiStickers` cache (thumbnail first, else static
/// WEBP — `StickerItem::display_file_id`). Ids without a resolved, downloaded
/// sticker are absent; the renderer falls back to the span text.
pub(in crate::ui) fn custom_emoji_paths(
    entities: &[TextEntity],
    stickers: Option<&quill::emoji::CustomEmojiStickers>,
    files: &quill::state::FileMap,
    media_roots: &[PathBuf],
) -> HashMap<i64, ImageSource> {
    let mut out = HashMap::new();
    for entity in entities {
        let TextEntityKind::CustomEmoji { custom_emoji_id } = entity.kind else {
            continue;
        };
        if out.contains_key(&custom_emoji_id) {
            continue;
        }
        let path = stickers
            .and_then(|stickers| stickers.lookup(custom_emoji_id))
            .and_then(|s| s.display_file_id())
            .and_then(|id| files.get(&id.0))
            .and_then(|f| f.usable_path())
            .and_then(|path| sandboxed_display_path(path, media_roots));
        if let Some(path) = path {
            out.insert(custom_emoji_id, ImageSource::from(path));
        }
    }
    out
}

/// Paint one entity run with the Phase 4.1 styles (bold/italic/…, spoiler,
/// code/pre, links). Shared by plain runs and quote-block runs.
/// `emoji_paths` maps resolved custom emoji ids to sticker images; a run
/// carrying an id renders the image inline (1.25× the text size) and falls
/// back to its text while unresolved.
fn paint_text_run(
    order: u64,
    breaks: CopyBreaks,
    run: &TextRun,
    index: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &revealed::Revealed,
    emoji_paths: &HashMap<i64, ImageSource>,
    // Decoded animated custom emoji, drawn by the conversation's
    // animation layer (`anim_layer`); they take precedence over stills.
    layered: &HashMap<i64, StickerView>,
    // Settings → Appearance: message font size.
    font: Pixels,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let run_id = format!(
        "msg-run-{}-{}-{}-{index}",
        msg_key.0, msg_key.1, is_caption as u64
    );
    let style = &run.style;
    let revealed =
        !style.spoiler || revealed.spoiler_shown(&(msg_key.0, msg_key.1, index as u64, is_caption));
    if !revealed {
        let key = (msg_key.0, msg_key.1, index as u64, is_caption);
        // The text keeps its room but is invisible; specks in the text's
        // color drift over it (tdesktop).
        let layer = super::anim_layer::current();
        let specks = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let color = window.text_style().color;
                super::spoiler_fx::layer_text_specks(
                    layer.as_ref(),
                    bounds,
                    bounds.origin,
                    color,
                    window,
                );
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        return div()
            .id(run_id)
            .relative()
            .role(Role::Button)
            .aria_label(tr(keys::Q_MISC_REVEAL_SPOILER))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.message_ui.revealed.reveal_spoiler(key);
                super::spoiler_fx::mark_revealed(key);
                cx.notify();
            }))
            .child(
                div()
                    .text_color(gpui_kit::transparent_black())
                    .child(run.text.clone()),
            )
            .child(specks)
            .into_any_element();
    }
    let edge = font * 1.25;
    let emoji_image = run.custom_emoji_id.and_then(|id| {
        if let Some(clip) = layered.get(&id) {
            // Small emoji look the same at 30 fps.
            return Some(
                super::anim_layer::frames(clip.clone())
                    .flex_none()
                    .size(edge)
                    .into_any_element(),
            );
        }
        let fallback_text = run.text.clone();
        emoji_paths.get(&id).map(|source| {
            img(source.clone())
                .id(format!("{run_id}-emoji"))
                .w(edge)
                .h(edge)
                .aspect_square()
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || div().child(fallback_text.clone()).into_any_element())
                .into_any_element()
        })
    });
    if let Some(image) = emoji_image {
        // A custom emoji inside a link keeps the link (role + click); the
        // image itself carries no text styling.
        if let Some(link) = run.link.clone() {
            return div()
                .id(run_id)
                .role(Role::Link)
                .aria_label(run.text.clone())
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.queue_link(link.clone(), msg_key, cx);
                }))
                .child(image)
                .into_any_element();
        }
        // A tap shows which pack the emoji comes from.
        if let Some(emoji_id) = run.custom_emoji_id {
            return div()
                .id(format!("{run_id}-tap"))
                .role(Role::Button)
                .aria_label(tr(keys::Q_MISC_CUSTOM_EMOJI))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tap_custom_emoji(emoji_id, cx);
                }))
                .child(image)
                .into_any_element();
        }
        return image.into_any_element();
    }
    let mut el = div().id(run_id).when(!run.text.trim().is_empty(), |el| {
        el.role(if run.link.is_some() {
            Role::Link
        } else {
            Role::Label
        })
        .aria_label(run.text.clone())
    });
    if style.bold {
        el = el.font_weight(FontWeight::BOLD);
    }
    if style.italic {
        el = el.italic();
    }
    if style.underline {
        el = el.underline();
    }
    if style.strikethrough {
        el = el.line_through();
    }
    if style.code || style.pre {
        el = el.font_family(MONO_FONT);
    }
    if style.pre {
        return pre_block(order, breaks, run, msg_key, is_caption, index, font, cx);
    } else if style.code {
        el = el.bg(fill_muted()).rounded_sm().px_1();
    }
    if let Some(link) = run.link.clone() {
        el = el
            .text_color(accent_info())
            .underline()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.queue_link(link.clone(), msg_key, cx);
            }));
    }
    el.child(run.text.clone()).into_any_element()
}

fn run_id_for_pre(msg_key: (i64, u64), is_caption: bool, index: usize) -> String {
    format!(
        "msg-pre-{}-{}-{}-{index}",
        msg_key.0, msg_key.1, is_caption as u64
    )
}

/// A `pre` / `preCode` block like Telegram Desktop's: the language (when
/// there is one) above the code, and a copy button in the corner that shows
/// while the pointer is over the block.
fn pre_block(
    order: u64,
    breaks: CopyBreaks,
    run: &TextRun,
    msg_key: (i64, u64),
    is_caption: bool,
    index: usize,
    font: Pixels,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let id = run_id_for_pre(msg_key, is_caption, index);
    let group: SharedString = format!("{id}-group").into();
    let code = run.text.trim_end_matches('\n').to_string();
    let copy_text = code.clone();
    let language = run
        .style
        .language
        .clone()
        .filter(|language| !language.trim().is_empty());
    // Highlighted by language off the main thread; plain until ready.
    let background = bg_code();
    let styled = match super::code_highlight::lookup(
        run.style.language.as_deref().unwrap_or_default(),
        &code,
    ) {
        (super::code_highlight::LookupView::Ready(spans), _) => {
            super::code_highlight::styled(&code, &spans, background)
        }
        (_, job) => {
            if let Some(job) = job {
                super::code_highlight::start(job, cx);
            }
            StyledText::new(code.clone())
        }
    };
    // The code takes part in the text selection like any paragraph.
    let body = super::selectable_text::SelectableRichText::new(
        format!("{id}-text"),
        code.clone().into(),
        styled,
    )
    .selection_color(accent().opacity(0.35).into())
    .message(msg_key)
    .document_order(order)
    .copy_breaks(breaks);
    div()
        .id(id.clone())
        .group(group.clone())
        .debug_selector({
            let id = id.clone();
            move || id
        })
        .relative()
        .w_full()
        .bg(background)
        .rounded_md()
        .px_2()
        .py_1()
        .my_1()
        .font_family(MONO_FONT)
        .when_some(language, |this, language| {
            // tdesktop copies the block on a click on this line.
            let text = copy_text.clone();
            this.child(
                div()
                    .id(format!("{id}-language"))
                    .text_size(font * 0.8)
                    .text_color(text_muted())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_entity_text(text.clone(), cx);
                    }))
                    .child(language),
            )
        })
        .child(div().pr_6().child(body))
        .child(
            div()
                .absolute()
                .top_1()
                .right_1()
                .invisible()
                .group_hover(group, |style| style.visible())
                .child(
                    Button::new(format!("{id}-copy"))
                        .icon(IconName::Copy)
                        .xsmall()
                        .ghost()
                        .tooltip(tr(keys::Q_MISC_COPY))
                        .accessibility_label(tr(keys::Q_MISC_COPY_CODE))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_entity_text(copy_text.clone(), cx);
                        })),
                ),
        )
        .into_any_element()
}

/// One blockquote block: quote styling (accent bar, like `reply_quote_strip`)
/// with long quotes collapsed to `QUOTE_COLLAPSE_LINES` lines and a kit
/// "Show more"/"Show less" affordance. `start` is the group's first run
/// index; expansion state is the quotes half of `Revealed`.
#[allow(clippy::too_many_arguments)]
fn quote_block(
    order: u64,
    breaks: CopyBreaks,
    group: &[TextRun],
    start: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    fill_all: bool,
    revealed: &revealed::Revealed,
    emoji_paths: &HashMap<i64, ImageSource>,
    layered: &HashMap<i64, StickerView>,
    // Settings → Appearance: message font size.
    font: Pixels,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let quote_text: String = group.iter().map(|run| run.text.as_str()).collect();
    let quote_rtl = quill::text::is_rtl_text(&quote_text);
    let key = (msg_key.0, msg_key.1, start as u64, is_caption);
    let expanded = revealed.quote_expanded(&key);
    let collapsible = quote_collapses(&quote_text);
    let shown: Vec<TextRun> = if collapsible && !expanded {
        // Truncate to the first QUOTE_COLLAPSE_LINES lines, keeping each
        // run's own styling on the visible portion.
        let mut remaining = collapsed_quote_len(&quote_text);
        let mut shown = Vec::new();
        for run in group {
            if remaining == 0 {
                break;
            }
            let shown_len = remaining.min(run.text.len());
            remaining -= shown_len;
            let mut shown_run = run.clone();
            shown_run.text.truncate(shown_len);
            shown.push(shown_run);
        }
        shown
    } else {
        group.to_vec()
    };
    let runs_row = inline_paragraph(
        order,
        breaks,
        &shown,
        start,
        msg_key,
        is_caption,
        fill_all,
        revealed,
        emoji_paths,
        layered,
        font,
        None,
        cx,
    );
    let mut block = div()
        .id(format!("msg-quote-{}-{start}", msg_key.1))
        .w_full()
        .mt_1()
        .mb_1()
        .px_2()
        .py_1()
        .rounded_md()
        .when(quote_rtl, |this| this.border_r_2())
        .when(!quote_rtl, |this| this.border_l_2())
        .border_color(accent())
        .bg(bg_canvas())
        .child(runs_row);
    if collapsible {
        let label = if expanded {
            tr(keys::Q_MISC_SHOW_LESS)
        } else {
            tr(keys::Q_MISC_SHOW_MORE)
        };
        block = block.child(
            Button::new(format!("msg-quote-toggle-{}-{start}", msg_key.1))
                .label(label)
                .ghost()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.message_ui.revealed.toggle_quote(key);
                    cx.notify();
                })),
        );
    }
    block.into_any_element()
}

/// Render message text or a caption with text-entity styling (Phase 4.1).
///
/// Runs come from `styled_runs`, so nested entities combine additively
/// (bold inside italic renders bold italic). `code` is a monospace chip,
/// `pre` a full-width monospace block, and spoilers render as opaque blocks
/// until tapped — reveal state lives on the app, keyed by
/// `(row_id, run index, is_caption)`. Links keep their existing
/// accent-color + open-on-click behavior. Consecutive quote runs render as
/// one blockquote block, collapsing past `QUOTE_COLLAPSE_LINES` lines.
pub(in crate::ui) fn rich_text_line(
    text: &str,
    entities: &[TextEntity],
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &revealed::Revealed,
    // Settings → Appearance: message font size (was hardcoded text_sm).
    font: Pixels,
    // Resolved custom emoji sticker images (id → path); empty when none.
    emoji_paths: &HashMap<i64, ImageSource>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    rich_text_reserving(
        text,
        entities,
        msg_key,
        is_caption,
        revealed,
        font,
        emoji_paths,
        &HashMap::new(),
        None,
        cx,
    )
}

/// Clickable span inside an inline paragraph.
#[derive(Clone)]
enum InlineAction {
    Link(quill::text::LinkTarget),
    /// Inline `code`: a click copies it (Telegram Desktop).
    CopyCode(String),
    RevealSpoiler((i64, u64, u64, bool)),
}

mod link_preview_tile;
mod measure;
pub(in crate::ui) mod revealed;
pub(in crate::ui) use measure::{RichTextSource, measure_rich_text};
mod of;
mod paragraph;
use paragraph::{ClickTarget, ParagraphText, paragraph_text};
mod rich_text_reserving;
#[allow(unused_imports)]
pub use rich_text_reserving::*;
mod rich_block_element;
#[allow(unused_imports)]
pub use rich_block_element::*;

/// Opacity of the in-bubble time row (time, receipt ticks, views, edited).
/// Incoming bubbles keep it quiet (0.7); on an outgoing bubble the text is
/// light on the accent fill and anything below full opacity falls under
/// WCAG AA (3.3:1 light, 3.1:1 dark at 0.7; the dark accent only reaches
/// 4.6:1 with full white).
fn footer_alpha(outgoing: bool) -> f32 {
    if outgoing { 1.0 } else { 0.7 }
}

#[cfg(test)]
mod footer_alpha_tests {
    /// Outgoing meta is full opacity (AA on the accent fill); incoming
    /// stays quiet.
    #[test]
    fn outgoing_meta_is_opaque() {
        assert_eq!(super::footer_alpha(true), 1.0);
        assert!(super::footer_alpha(false) < 1.0);
    }
}

#[cfg(test)]
mod avatar_flag_tests {
    #[cfg(target_os = "windows")]
    #[test]
    fn avatar_initials_take_a_flag_whole() {
        use super::avatar_initials;

        assert_eq!(avatar_initials("🇦🇱 Demo chat"), "🇦🇱D");
        assert_eq!(avatar_initials("Demo 🇦🇴"), "D🇦🇴");
        assert_eq!(avatar_initials("Demo chat"), "DC");
    }
}
