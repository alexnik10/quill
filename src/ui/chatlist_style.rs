//! Slice chatlist-list-style: the chat-list row preview line renderer.
//! Pure style inputs (`icon`, `entities`) come from
//! `quill::chatlist_style`; this module only paints them.
#![deny(clippy::indexing_slicing)]

use super::line_room::LineRoom;
use super::message_text::MONO_FONT;
use super::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chatlist_style::{PreviewPiece, VisualPiece, visual_pieces};
use quill::text::{RunStyle, TextEntity, styled_runs};

/// A piece of the preview line before it is ordered for display.
enum Item {
    /// The sender ("Name: ") in the accent color.
    Prefix(String),
    Text(String, RunStyle),
    /// A custom emoji or emoji sprite, taken once it is placed.
    Picture(Option<Box<Div>>),
}

impl Item {
    fn picture(picture: Div) -> Self {
        Self::Picture(Some(Box::new(picture)))
    }
}

/// One styled text part of the preview line.
fn text_part(segment: String, style: &RunStyle) -> Div {
    let mut el = div().whitespace_nowrap().child(segment);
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
    if style.spoiler {
        el = el.bg(fill_muted()).text_color(fill_muted()).rounded_sm();
    }
    el
}
/// Size of a quote's line outside the chat list.
pub(crate) const QUOTE_TEXT: f32 = 12.;

/// The chat-row preview line — optional media icon plus the preview
/// text, plain or formatted via `styled_runs`. Single line: the
/// container truncates, so runs never wrap. Spoilers render hidden
/// (open the chat to reveal); links render unstyled and don't open from
/// the list row.
pub(crate) fn chat_list_preview_line(
    icon: Option<&str>,
    preview: &str,
    entities: &[TextEntity],
    // Images for the preview's custom emoji (animated when decoded).
    emoji: &std::collections::HashMap<i64, ImageSource>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    chat_list_preview_line_layered(
        icon,
        preview,
        entities,
        emoji,
        &std::collections::HashMap::new(),
        None,
        (QUOTE_TEXT, None),
        accent().into(),
        muted,
    )
}

/// [`chat_list_preview_line`] whose decoded animated emoji (`layered`)
/// are painted by the chat list's animation layer (`anim_layer`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn chat_list_preview_line_layered(
    icon: Option<&str>,
    preview: &str,
    entities: &[TextEntity],
    emoji: &std::collections::HashMap<i64, ImageSource>,
    layered: &std::collections::HashMap<i64, super::sticker_player::StickerView>,
    // The sender ("Name: ") in the accent color. Right-to-left previews lay it out as the
    // first run of the one line (Telegram Desktop builds "from: text" as one
    // `Ui::Text::String`, so a Latin name makes the paragraph left-to-right); the caller
    // draws the prefix itself for every other preview.
    prefix: Option<String>,
    // Size of the text (emoji are a little larger), and the height of its line
    // where that is a written one.
    (size, line_height): (f32, Option<f32>),
    // The sender's colour in `prefix`.
    sender: Hsla,
    // Text colour (the selected row passes a higher-contrast one).
    muted: Hsla,
) -> AnyElement {
    // One line, as in Telegram Desktop: line breaks read as spaces (same
    // byte length, so entity offsets still hold).
    let preview = preview.replace(['\n', '\r'], " ");
    // Emoji the active set draws need the run-by-run row below; the
    // system font keeps the single text node.
    let sprites =
        !quill::text::has_rtl_text(&preview) && super::emoji_sprites::pieces(&preview).is_some();
    if entities.is_empty() && !sprites {
        // A single text node, so an overlong preview ends in an ellipsis.
        let preview = quill::display_text::filtered(&preview);
        let text = match icon {
            Some(glyph) => format!("{glyph} {preview}"),
            None => preview.into_owned(),
        };
        let mut highlights = Vec::new();
        let text = match &prefix {
            Some(prefix) => {
                highlights.push((
                    0..prefix.len(),
                    HighlightStyle {
                        color: Some(sender),
                        ..Default::default()
                    },
                ));
                format!("{prefix}{text}")
            }
            None => text,
        };
        return div()
            .text_size(px(size))
            .truncate()
            .line_room(size, line_height)
            .text_color(muted)
            .child(super::bidi_line::one_line(text, highlights, Vec::new()))
            .into_any_element();
    }
    // Right-to-left text without pictures to place: one bidi-correct line (typing-order
    // elision, right-aligned like Telegram Desktop's one-line text).
    if quill::text::has_rtl_text(&preview) {
        let runs = shown_runs(&preview, entities);
        let pictures = runs.iter().any(|run| {
            run.custom_emoji_id
                .is_some_and(|id| layered.contains_key(&id) || emoji.contains_key(&id))
        });
        if !pictures {
            let mut text = String::new();
            let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
            let mut mono: Vec<(std::ops::Range<usize>, SharedString)> = Vec::new();
            if let Some(prefix) = &prefix {
                text.push_str(prefix);
                highlights.push((
                    0..prefix.len(),
                    HighlightStyle {
                        color: Some(sender),
                        ..Default::default()
                    },
                ));
            }
            if let Some(glyph) = icon {
                text.push_str(glyph);
                text.push(' ');
            }
            for run in &runs {
                let start = text.len();
                text.push_str(&run.text);
                let range = start..text.len();
                let style = &run.style;
                let mut highlight = HighlightStyle::default();
                if style.bold {
                    highlight.font_weight = Some(FontWeight::BOLD);
                }
                if style.italic {
                    highlight.font_style = Some(FontStyle::Italic);
                }
                if style.underline {
                    highlight.underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    });
                }
                if style.strikethrough {
                    highlight.strikethrough = Some(StrikethroughStyle {
                        thickness: px(1.),
                        ..Default::default()
                    });
                }
                if style.code || style.pre {
                    mono.push((range.clone(), MONO_FONT.into()));
                }
                if style.spoiler {
                    highlight.fade_out = Some(1.);
                    highlight.background_color = Some(fill_muted().into());
                }
                if highlight != HighlightStyle::default() {
                    highlights.push((range, highlight));
                }
            }
            return div()
                .text_size(px(size))
                .truncate()
                .line_room(size, line_height)
                .text_color(muted)
                .child(super::bidi_line::one_line(text, highlights, mono))
                .into_any_element();
        }
    }
    // The line's pieces in typing order; a right-to-left line is drawn in
    // the order UAX #9 gives them (`quill::chatlist_style::visual_pieces`).
    let mut items: Vec<Item> = Vec::new();
    if let Some(prefix) = prefix {
        items.push(Item::Prefix(prefix));
    }
    if let Some(glyph) = icon {
        items.push(Item::Text(format!("{glyph} "), RunStyle::default()));
    }
    let emoji_side = px(size + 2.);
    let key = line_key(&preview);
    for (index, run) in shown_runs(&preview, entities).into_iter().enumerate() {
        if run.text.is_empty() {
            continue;
        }
        if let Some(clip) = run.custom_emoji_id.and_then(|id| layered.get(&id)) {
            let frames = super::anim_layer::frames(clip.clone());
            items.push(Item::picture(
                div().child(frames.size(emoji_side).flex_none()),
            ));
            continue;
        }
        if let Some(source) = run.custom_emoji_id.and_then(|id| emoji.get(&id)) {
            items.push(Item::picture(
                div().child(
                    img(source.clone())
                        .id(SharedString::from(format!("preview-emoji-{key}-{index}")))
                        .size(emoji_side)
                        .aspect_square()
                        .object_fit(ObjectFit::Contain),
                ),
            ));
            continue;
        }
        let style = run.style;
        let pieces = (!style.spoiler && !style.code && !style.pre)
            .then(|| super::emoji_sprites::pieces(&run.text))
            .flatten();
        match pieces {
            Some(pieces) => {
                for piece in pieces {
                    let segment = run.text.get(piece.range).unwrap_or_default().to_string();
                    items.push(match piece.image {
                        Some(image) => Item::picture(
                            div().child(
                                img(ImageSource::Render(image))
                                    .size(emoji_side)
                                    .object_fit(ObjectFit::Contain),
                            ),
                        ),
                        None => Item::Text(segment, style.clone()),
                    });
                }
            }
            None => items.push(Item::Text(run.text, style)),
        }
    }
    let rtl = quill::text::has_rtl_text(&preview);
    let order: Vec<VisualPiece> = if rtl {
        let pieces: Vec<PreviewPiece<'_>> = items
            .iter()
            .map(|item| match item {
                Item::Prefix(text) | Item::Text(text, _) => PreviewPiece::Text(text),
                Item::Picture(_) => PreviewPiece::Picture,
            })
            .collect();
        visual_pieces(&pieces)
    } else {
        (0..items.len())
            .map(|piece| VisualPiece { piece, text: None })
            .collect()
    };
    let mut parts: Vec<(bool, Div)> = Vec::new();
    for VisualPiece { piece, text } in order {
        let Some(item) = items.get_mut(piece) else {
            continue;
        };
        let shown = |whole: &str| match &text {
            Some(range) => whole.get(range.clone()).unwrap_or_default().to_string(),
            None => whole.to_string(),
        };
        match item {
            Item::Prefix(prefix) => {
                parts.push((false, div().text_color(sender).child(shown(prefix))));
            }
            Item::Picture(picture) => {
                if let Some(picture) = picture.take() {
                    parts.push((false, *picture));
                }
            }
            Item::Text(whole, style) => parts.push((true, text_part(shown(whole), style))),
        }
    }
    // The last text run shrinks and ends in the ellipsis; everything
    // before it keeps its width.
    // A right-to-left line ends on the left, so its first text part shrinks.
    let last_text = if rtl {
        parts.iter().position(|(is_text, _)| *is_text)
    } else {
        parts.iter().rposition(|(is_text, _)| *is_text)
    };
    let mut line = div()
        .text_size(px(size))
        .overflow_hidden()
        .line_room(size, line_height)
        .whitespace_nowrap()
        .text_color(muted)
        .flex()
        .flex_row()
        .items_center()
        // A right-to-left line rests against the end edge (Telegram Desktop).
        .when(rtl, |line| line.justify_end());
    for (position, (_, part)) in parts.into_iter().enumerate() {
        line = line.child(if Some(position) == last_text {
            part.min_w_0()
                .flex_shrink(1.)
                .truncate()
                .line_room(size, line_height)
        } else {
            part.flex_none()
        });
    }
    line.into_any_element()
}

/// A stable per-preview key for element ids (GPUI animates an image
/// only when it has an id).
fn line_key(preview: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    preview.hash(&mut hasher);
    hasher.finish()
}

/// The preview's runs without what message text drops before shaping
/// (`quill::display_text`), counted across runs as a paragraph counts them.
fn shown_runs(preview: &str, entities: &[TextEntity]) -> Vec<quill::text::TextRun> {
    let mut state = quill::display_text::FilterState::default();
    let mut map = quill::display_text::SourceMap::default();
    let mut runs = styled_runs(preview, entities);
    for run in &mut runs {
        let mut shown = String::with_capacity(run.text.len());
        quill::display_text::push_filtered(&mut shown, &run.text, &mut state, &mut map);
        run.text = shown;
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::shown_runs;

    #[test]
    fn a_formatted_preview_loses_zalgo_marks_counted_across_its_runs() {
        let bold = quill::text::TextEntity {
            utf8_start: 0,
            utf8_end: 5,
            kind: quill::text::TextEntityKind::Bold,
        };
        let text = format!("e\u{0301}\u{0301}{}x\u{E0069}", "\u{0301}".repeat(30));
        let shown: String = shown_runs(&text, &[bold])
            .into_iter()
            .map(|run| run.text)
            .collect();
        assert_eq!(shown, "e\u{0301}\u{0301}x");
    }
}
