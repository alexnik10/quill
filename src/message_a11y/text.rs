//! Formatted-text (`TextEntity`) and `RichMessage` (`RichBlock`) screen-reader
//! formatting for `message_a11y`.
#![deny(clippy::indexing_slicing)]

use crate::lang::{keys, tr, tr_with, trn};
use crate::rich::RichBlock;
use crate::telegram::envelope::RichMessageContent;
use crate::text::{
    InlineSegment, Revealed, TextBlock, TextEntity, TextRun, inline_segments,
    is_attached_punctuation, is_hidden_spoiler, needs_space_before_marker, rich_part_first_run,
    shown_quote_runs, split_text_blocks, styled_runs,
};
use std::borrow::Cow;

/// Format a `FormattedText` (`text` + `entities`) into screen-reader lines
/// using the shared block splitter and inline grouping from `quill::text`.
pub(super) fn format_formatted_text(
    text: &str,
    entities: &[TextEntity],
    first_run: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &Revealed,
) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let runs = styled_runs(text, entities);
    let mut lines = Vec::new();
    for block in split_text_blocks(&runs) {
        match block {
            TextBlock::BlockQuote(range) => {
                let Some(group) = runs.get(range.clone()) else {
                    continue;
                };
                let start = first_run.saturating_add(range.start);
                let key = (msg_key.0, msg_key.1, start as u64, is_caption);
                let (shown, collapsed) = shown_quote_runs(group, key, revealed);
                let header = if collapsed {
                    format!(
                        "{}, {}",
                        tr(keys::Q_CHAT_BLOCK_QUOTE),
                        tr(keys::Q_MEDIA_A11Y_COLLAPSED)
                    )
                } else {
                    tr(keys::Q_CHAT_BLOCK_QUOTE).to_string()
                };
                let body = format_inline_runs(&shown, start, msg_key, is_caption, revealed);
                let body = body.trim_matches('\n');
                lines.push(header);
                if !body.trim().is_empty() {
                    lines.push(body.to_string());
                }
                lines.push(tr(keys::Q_MEDIA_A11Y_OUT_OF_BLOCK_QUOTE).to_string());
            }
            TextBlock::CodeBlock(index) => {
                let Some(run) = runs.get(index) else {
                    continue;
                };
                let run_index = first_run.saturating_add(index);
                // Match `paint_text_run` precedence: quote -> hidden spoiler -> pre.
                if is_hidden_spoiler(run, run_index, msg_key, is_caption, revealed) {
                    lines.push(tr(keys::MENU_FORMATTING_SPOILER).to_string());
                    continue;
                }
                let header = match run
                    .style
                    .language
                    .as_deref()
                    .map(str::trim)
                    .filter(|lang| !lang.is_empty())
                {
                    Some(lang) => format!("{}, {lang}", tr(keys::Q_MEDIA_A11Y_CODE)),
                    None => tr(keys::Q_MEDIA_A11Y_CODE).to_string(),
                };
                let code = run.text.trim_end_matches('\n');
                lines.push(header);
                if !code.is_empty() {
                    lines.push(code.to_string());
                }
                lines.push(tr(keys::Q_MEDIA_A11Y_OUT_OF_CODE).to_string());
            }
            TextBlock::Paragraph(range) => {
                let Some(slice) = runs.get(range.clone()) else {
                    continue;
                };
                let start = first_run.saturating_add(range.start);
                let rendered = format_inline_runs(slice, start, msg_key, is_caption, revealed);
                let trimmed = rendered.trim_matches('\n');
                if !trimmed.trim().is_empty() {
                    lines.push(trimmed.to_string());
                }
            }
        }
    }
    lines
}

/// Format inline runs with `"Link <text>"` for `LinkTarget::Url` and collapsed
/// `"Spoiler"` for hidden spoilers. Bold/italic/underline/strikethrough, inline
/// code, and non-URL entities read as plain text.
fn format_inline_runs(
    runs: &[TextRun],
    first_index: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &Revealed,
) -> String {
    let link_label = tr(keys::INFO_LINK_LABEL);
    let spoiler_label = tr(keys::MENU_FORMATTING_SPOILER);
    let mut out = String::new();
    let mut prev_was_marker = false;
    for segment in inline_segments(runs, first_index, msg_key, is_caption, revealed) {
        match segment {
            InlineSegment::Text(text) => {
                if prev_was_marker
                    && let Some(first) = text.chars().next()
                    && !first.is_whitespace()
                    && !is_attached_punctuation(first)
                {
                    out.push(' ');
                }
                out.push_str(&text);
                prev_was_marker = false;
            }
            InlineSegment::Link { text, .. } => {
                let lead_len = text.len() - text.trim_start().len();
                let lead = text.get(..lead_len).unwrap_or_default();
                let rest = text.get(lead_len..).unwrap_or_default();
                let core = rest.trim_end();
                let trail = rest.get(core.len()..).unwrap_or_default();
                if !core.is_empty() && !lead.is_empty() {
                    if lead.contains('\n')
                        || (!out.is_empty()
                            && !out.chars().next_back().is_some_and(char::is_whitespace))
                    {
                        out.push_str(lead);
                    }
                } else if needs_space_before_marker(&out) {
                    out.push(' ');
                }
                out.push_str(link_label);
                // A link over blank text shows no address, so none is read.
                if !core.is_empty() {
                    out.push(' ');
                    out.push_str(core);
                }
                if !trail.is_empty() {
                    out.push_str(trail);
                    prev_was_marker = false;
                } else {
                    prev_was_marker = true;
                }
            }
            InlineSegment::HiddenSpoiler => {
                if needs_space_before_marker(&out) {
                    out.push(' ');
                }
                out.push_str(spoiler_label);
                prev_was_marker = true;
            }
        }
    }
    out
}

/// Format all readable blocks of a `MessageContent::RichMessage` article.
pub(super) fn format_rich_message(
    rich: &RichMessageContent,
    msg_key: (i64, u64),
    revealed: &Revealed,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (block_index, block) in rich.blocks.iter().enumerate() {
        match block {
            RichBlock::Paragraph { text, entities, .. } => {
                lines.extend(format_formatted_text(
                    text,
                    entities,
                    rich_part_first_run(block_index, 0),
                    msg_key,
                    false,
                    revealed,
                ));
            }
            RichBlock::Heading {
                level,
                text,
                entities,
            } => {
                let heading = format_formatted_text(
                    text,
                    entities,
                    rich_part_first_run(block_index, 0),
                    msg_key,
                    false,
                    revealed,
                )
                .join(" ");
                if !heading.trim().is_empty() {
                    lines.push(tr_with(
                        keys::Q_MEDIA_A11Y_HEADING_LEVEL,
                        &[("level", &level.to_string()), ("text", &heading)],
                    ));
                }
            }
            RichBlock::List { ordered, items } => {
                if items.is_empty() {
                    continue;
                }
                lines.push(trn(
                    keys::Q_MEDIA_A11Y_LIST_ITEMS,
                    i32::try_from(items.len()).unwrap_or(i32::MAX),
                ));
                for (item_index, item) in items.iter().enumerate() {
                    let body = format_formatted_text(
                        &item.text,
                        &item.entities,
                        rich_part_first_run(block_index, item_index),
                        msg_key,
                        false,
                        revealed,
                    )
                    .join("\n");
                    if let Some(checked) = item.checked {
                        let status = tr(if checked {
                            keys::Q_MEDIA_A11Y_CHECKED
                        } else {
                            keys::Q_MEDIA_A11Y_NOT_CHECKED
                        });
                        if body.is_empty() {
                            lines.push(status.to_string());
                        } else {
                            lines.push(format!("{status}, {body}"));
                        }
                    } else {
                        let marker = if !item.label.is_empty() {
                            Cow::Borrowed(item.label.as_str())
                        } else if *ordered {
                            Cow::Owned(format!("{}.", item_index + 1))
                        } else {
                            Cow::Borrowed("•")
                        };
                        if body.is_empty() {
                            lines.push(marker.into_owned());
                        } else {
                            lines.push(format!("{marker} {body}"));
                        }
                    }
                }
                lines.push(tr(keys::Q_MEDIA_A11Y_OUT_OF_LIST).to_string());
            }
            RichBlock::Table { rows } => {
                if rows.is_empty() {
                    continue;
                }
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                lines.push(tr_with(
                    keys::Q_MEDIA_A11Y_TABLE_SIZE,
                    &[
                        ("rows", &rows.len().to_string()),
                        ("cols", &cols.to_string()),
                    ],
                ));
                for row in rows {
                    let cells: Vec<String> = row
                        .iter()
                        .map(|cell| cell.split_whitespace().collect::<Vec<_>>().join(" "))
                        .filter(|cell| !cell.is_empty())
                        .collect();
                    if !cells.is_empty() {
                        lines.push(cells.join(" | "));
                    }
                }
                lines.push(tr(keys::Q_MEDIA_A11Y_OUT_OF_TABLE).to_string());
            }
            RichBlock::Collapsible {
                header,
                header_entities,
                body,
                body_entities,
                ..
            } => {
                lines.extend(format_formatted_text(
                    header,
                    header_entities,
                    rich_part_first_run(block_index, 0),
                    msg_key,
                    false,
                    revealed,
                ));
                lines.extend(format_formatted_text(
                    body,
                    body_entities,
                    rich_part_first_run(block_index, 1),
                    msg_key,
                    false,
                    revealed,
                ));
            }
            RichBlock::Document {
                file_name, caption, ..
            } => {
                let details: Vec<&str> = [file_name.trim(), caption.trim()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect();
                if details.is_empty() {
                    lines.push(tr(keys::IN_DLG_FILE).to_string());
                } else {
                    lines.push(format!("{}: {}", tr(keys::IN_DLG_FILE), details.join(", ")));
                }
            }
            RichBlock::Photo { caption, .. } => {
                let caption = caption.trim();
                if caption.is_empty() {
                    lines.push(tr(keys::IN_DLG_PHOTO).to_string());
                } else {
                    lines.push(format!("{}: {caption}", tr(keys::IN_DLG_PHOTO)));
                }
            }
            RichBlock::Video { caption, .. } => {
                let caption = caption.trim();
                if caption.is_empty() {
                    lines.push(tr(keys::IN_DLG_VIDEO).to_string());
                } else {
                    lines.push(format!("{}: {caption}", tr(keys::IN_DLG_VIDEO)));
                }
            }
            RichBlock::ButtonRow { .. }
            | RichBlock::Divider
            | RichBlock::Empty
            | RichBlock::Unsupported { .. } => {}
        }
    }
    if !rich.is_full {
        lines.push(tr(keys::Q_MEDIA_A11Y_NOT_FULLY_LOADED).to_string());
    }
    lines
}
