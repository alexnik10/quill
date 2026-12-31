//! Shared block and inline formatted-text helpers built on [`super::styled_runs`],
//! used by both the UI renderer (`text_at`, `inline_paragraph`, `quote_block`)
//! and `message_a11y` so spoiler keys, block splitting, quote truncation, and
//! link grouping never drift apart.
#![deny(clippy::indexing_slicing)]

use super::{LinkTarget, Revealed, RunKey, TextRun, collapsed_quote_len, quote_collapses};
use crate::lang::{keys, tr};
use std::borrow::Cow;
use std::ops::Range;

/// Top-level syntactic blocks of a slice of [`TextRun`]s.
///
/// Matches `text_at`: contiguous `quote` runs form one `BlockQuote`, each `pre`
/// run stays its own `CodeBlock` (adjacent `pre` runs are never merged), and
/// maximal stretches of non-quote/non-pre runs form a `Paragraph`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextBlock {
    BlockQuote(Range<usize>),
    CodeBlock(usize),
    Paragraph(Range<usize>),
}

/// Split `runs` into top-level blocks without inspecting reveal state.
pub fn split_text_blocks(runs: &[TextRun]) -> Vec<TextBlock> {
    let mut blocks = Vec::new();
    let mut index = 0;
    while let Some(run) = runs.get(index) {
        let start = index;
        if run.style.quote {
            while runs.get(index).is_some_and(|run| run.style.quote) {
                index += 1;
            }
            blocks.push(TextBlock::BlockQuote(start..index));
            continue;
        }
        if run.style.pre {
            blocks.push(TextBlock::CodeBlock(index));
            index += 1;
            continue;
        }
        while runs
            .get(index)
            .is_some_and(|run| !run.style.quote && !run.style.pre)
        {
            index += 1;
        }
        blocks.push(TextBlock::Paragraph(start..index));
    }
    blocks
}

/// The visible runs of a block quote and whether it is currently collapsed.
///
/// Shared by `quote_block` and `message_a11y` so collapsed quotes truncate at
/// the exact same byte boundary while preserving each run's styling and index.
pub fn shown_quote_runs<'a>(
    group: &'a [TextRun],
    key: RunKey,
    revealed: &Revealed,
) -> (Cow<'a, [TextRun]>, bool) {
    let quote_text: String = group.iter().map(|run| run.text.as_str()).collect();
    let collapsible = quote_collapses(&quote_text);
    let expanded = revealed.quote_expanded(&key);
    if collapsible && !expanded {
        let mut remaining = collapsed_quote_len(&quote_text);
        let mut shown = Vec::new();
        for run in group {
            if remaining == 0 {
                break;
            }
            let mut shown_len = remaining.min(run.text.len());
            while shown_len > 0 && !run.text.is_char_boundary(shown_len) {
                shown_len -= 1;
            }
            if shown_len == 0 {
                break;
            }
            remaining = remaining.saturating_sub(shown_len);
            let mut shown_run = run.clone();
            shown_run.text.truncate(shown_len);
            shown.push(shown_run);
        }
        (Cow::Owned(shown), true)
    } else {
        (Cow::Borrowed(group), false)
    }
}

/// One grouped inline segment for accessible text generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSegment {
    /// Plain visible text (including fallback text of custom emoji and
    /// non-URL entities such as `@mentions`, `#hashtags`, or inline code).
    Text(String),
    /// A web/tg URL link (`LinkTarget::Url`), assembled strictly from visible
    /// sub-runs so nested hidden spoilers never leak through `label`.
    Link { url: String, text: String },
    /// One or more adjacent hidden spoiler runs collapsed into a single marker.
    HiddenSpoiler,
}

/// True when `run` at `run_index` is a spoiler that has not been revealed yet.
pub fn is_hidden_spoiler(
    run: &TextRun,
    run_index: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &Revealed,
) -> bool {
    run.style.spoiler
        && !revealed.spoiler_shown(&(msg_key.0, msg_key.1, run_index as u64, is_caption))
}

/// Group inline runs into visible text, merged `LinkTarget::Url` segments, and
/// collapsed hidden spoilers.
///
/// Adjacent visible runs carrying the exact same `LinkTarget::Url` merge into
/// one `InlineSegment::Link` whose `text` is concatenated from each run's
/// visible `run.text` (never from `LinkTarget::Url::label`, which copies the
/// whole entity text including any hidden spoilers). Adjacent hidden spoilers
/// collapse into a single `InlineSegment::HiddenSpoiler` and suppress any
/// nested link or inline code.
pub fn inline_segments(
    runs: &[TextRun],
    first_index: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &Revealed,
) -> Vec<InlineSegment> {
    let mut segments: Vec<InlineSegment> = Vec::new();
    let mut active_link: Option<&LinkTarget> = None;
    // Drop a trailing whitespace-only `Link` sliver left behind when a `TextUrl`
    // with non-whitespace label text was split by a hidden spoiler (e.g.
    // `[ ||secret||](url)`), while keeping genuinely whitespace-only links like
    // `[   ](url)` intact so they still fall back to `url`.
    let flush_link = |segments: &mut Vec<InlineSegment>, active: &mut Option<&LinkTarget>| {
        if let Some(LinkTarget::Url { label, .. }) = active.take()
            && label.as_deref().is_some_and(|l| !l.trim().is_empty())
            && matches!(segments.last(), Some(InlineSegment::Link { text, .. }) if text.trim().is_empty())
        {
            segments.pop();
        }
    };
    for (offset, run) in runs.iter().enumerate() {
        if run.text.is_empty() {
            continue;
        }
        let run_index = first_index.saturating_add(offset);
        if is_hidden_spoiler(run, run_index, msg_key, is_caption, revealed) {
            flush_link(&mut segments, &mut active_link);
            if segments.last() != Some(&InlineSegment::HiddenSpoiler) {
                segments.push(InlineSegment::HiddenSpoiler);
            }
            continue;
        }
        if let Some(link @ LinkTarget::Url { url, .. }) = &run.link {
            if active_link == Some(link)
                && let Some(InlineSegment::Link { text, .. }) = segments.last_mut()
            {
                text.push_str(&run.text);
            } else {
                flush_link(&mut segments, &mut active_link);
                active_link = Some(link);
                segments.push(InlineSegment::Link {
                    url: url.clone(),
                    text: run.text.clone(),
                });
            }
            continue;
        }
        flush_link(&mut segments, &mut active_link);
        if let Some(InlineSegment::Text(text)) = segments.last_mut() {
            text.push_str(&run.text);
        } else {
            segments.push(InlineSegment::Text(run.text.clone()));
        }
    }
    flush_link(&mut segments, &mut active_link);
    segments
}

/// True when a space should be inserted before a synthetic marker (`Spoiler`,
/// `Link`) appended to `out`.
pub fn needs_space_before_marker(out: &str) -> bool {
    out.chars().next_back().is_some_and(|ch| {
        !ch.is_whitespace() && !matches!(ch, '(' | '[' | '{' | '"' | '\'' | '“' | '«')
    })
}

/// True when `ch` attaches directly to the preceding word without a space.
pub fn is_attached_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '.' | ',' | '!' | '?' | ':' | ';' | ')' | ']' | '}' | '"' | '\'' | '”' | '»'
    )
}

/// Plain accessible label for an inline paragraph (`inline_paragraph`'s
/// `Role::Label`): preserves custom-emoji fallback text without `\u{2003}`
/// placeholders and replaces hidden spoilers with `"Spoiler"`, without adding
/// `"Link"` / `"Block quote"` verbal wrappers (which belong in `message_a11y`).
pub fn plain_accessible_text(
    runs: &[TextRun],
    first_index: usize,
    msg_key: (i64, u64),
    is_caption: bool,
    revealed: &Revealed,
) -> String {
    let spoiler = tr(keys::MENU_FORMATTING_SPOILER);
    let mut out = String::new();
    let mut prev_was_spoiler = false;
    for (offset, run) in runs.iter().enumerate() {
        if run.text.is_empty() {
            continue;
        }
        let run_index = first_index.saturating_add(offset);
        if is_hidden_spoiler(run, run_index, msg_key, is_caption, revealed) {
            if !prev_was_spoiler {
                if needs_space_before_marker(&out) {
                    out.push(' ');
                }
                out.push_str(spoiler);
                prev_was_spoiler = true;
            }
            continue;
        }
        if prev_was_spoiler
            && let Some(first) = run.text.chars().next()
            && !first.is_whitespace()
            && !is_attached_punctuation(first)
        {
            out.push(' ');
        }
        out.push_str(&run.text);
        prev_was_spoiler = false;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{TextEntity, TextEntityKind, styled_runs};

    fn entity(start: usize, end: usize, kind: TextEntityKind) -> TextEntity {
        TextEntity {
            utf8_start: start,
            utf8_end: end,
            kind,
        }
    }

    #[test]
    fn split_text_blocks_keeps_adjacent_pre_runs_separate_and_groups_quotes() {
        let text = "intro\nquoted bold\ncode1code2\noutro";
        let runs = styled_runs(
            text,
            &[
                entity(6, 17, TextEntityKind::BlockQuote),
                entity(13, 17, TextEntityKind::Bold),
                entity(
                    18,
                    23,
                    TextEntityKind::PreCode {
                        language: "rs".into(),
                    },
                ),
                entity(23, 28, TextEntityKind::Pre),
            ],
        );
        let blocks = split_text_blocks(&runs);
        assert_eq!(
            blocks,
            vec![
                TextBlock::Paragraph(0..1),
                TextBlock::BlockQuote(1..3),
                TextBlock::Paragraph(3..4),
                TextBlock::CodeBlock(4),
                TextBlock::CodeBlock(5),
                TextBlock::Paragraph(6..7),
            ]
        );
    }

    #[test]
    fn link_with_nested_hidden_spoiler_does_not_leak_secret() {
        crate::lang::isolate_thread();
        let text = "click secret";
        let runs = styled_runs(
            text,
            &[
                entity(
                    0,
                    text.len(),
                    TextEntityKind::TextUrl {
                        url: "https://example.com".into(),
                    },
                ),
                entity(6, text.len(), TextEntityKind::Spoiler),
            ],
        );
        let mut revealed = Revealed::default();
        let hidden = inline_segments(&runs, 0, (1, 10), false, &revealed);
        assert_eq!(
            hidden,
            vec![
                InlineSegment::Link {
                    url: "https://example.com".into(),
                    text: "click ".into(),
                },
                InlineSegment::HiddenSpoiler,
            ]
        );
        assert_eq!(
            plain_accessible_text(&runs, 0, (1, 10), false, &revealed),
            "click Spoiler"
        );

        revealed.reveal_spoiler((1, 10, 1, false));
        let shown = inline_segments(&runs, 0, (1, 10), false, &revealed);
        assert_eq!(
            shown,
            vec![InlineSegment::Link {
                url: "https://example.com".into(),
                text: "click secret".into(),
            }]
        );
        assert_eq!(
            plain_accessible_text(&runs, 0, (1, 10), false, &revealed),
            "click secret"
        );
    }

    #[test]
    fn link_with_nested_bold_merges_into_one_segment() {
        let text = "click here";
        let runs = styled_runs(
            text,
            &[
                entity(
                    0,
                    text.len(),
                    TextEntityKind::TextUrl {
                        url: "https://example.com".into(),
                    },
                ),
                entity(6, text.len(), TextEntityKind::Bold),
            ],
        );
        assert_eq!(runs.len(), 2);
        let segments = inline_segments(&runs, 0, (1, 10), false, &Revealed::default());
        assert_eq!(
            segments,
            vec![InlineSegment::Link {
                url: "https://example.com".into(),
                text: "click here".into(),
            }]
        );
    }

    #[test]
    fn adjacent_hidden_spoiler_runs_collapse_and_preserve_custom_emoji_fallback() {
        crate::lang::isolate_thread();
        let text = "Hi 🔥 secret1secret2!";
        let emoji_start = "Hi ".len();
        let emoji_end = emoji_start + "🔥".len();
        let s1_start = emoji_end + 1;
        let s1_end = s1_start + "secret1".len();
        let s2_end = s1_end + "secret2".len();
        let runs = styled_runs(
            text,
            &[
                entity(
                    emoji_start,
                    emoji_end,
                    TextEntityKind::CustomEmoji {
                        custom_emoji_id: 99,
                    },
                ),
                entity(s1_start, s2_end, TextEntityKind::Spoiler),
                entity(s1_start, s1_end, TextEntityKind::Bold),
            ],
        );
        let label = plain_accessible_text(&runs, 0, (1, 10), false, &Revealed::default());
        assert_eq!(label, "Hi 🔥 Spoiler!");
        assert!(!label.contains('\u{2003}'));
    }

    #[test]
    fn shown_quote_runs_truncates_collapsed_quotes_and_expands_on_toggle() {
        let text = "line1\nline2\nline3\nline4";
        let runs = styled_runs(text, &[entity(0, text.len(), TextEntityKind::BlockQuote)]);
        let key = (1, 10, 0, false);
        let mut revealed = Revealed::default();
        let (shown, collapsed) = shown_quote_runs(&runs, key, &revealed);
        assert!(collapsed);
        let joined: String = shown.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(joined, "line1\nline2\nline3");

        revealed.toggle_quote(key);
        let (shown, collapsed) = shown_quote_runs(&runs, key, &revealed);
        assert!(!collapsed);
        let joined: String = shown.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(joined, text);
    }
}
