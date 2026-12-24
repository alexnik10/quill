//! Long-message handling for the composer (tdesktop `ApiWrap::sendMessage`
//! cuts text over `PremiumLimits::messageLengthCurrent()` into several
//! messages with `TextUtilities::CutPart`; editing refuses instead and
//! shows `CharactersLimitLabel`).
//!
//! The limit comes from the TDLib option `message_text_length_max`
//! (default 4096, raised for Premium). Lengths are counted in UTF-16 code
//! units of the text *after* the composer markup is parsed (the units
//! tdesktop's `QString::size()` and `TextEntity` offsets use), which is
//! never smaller than the scalar-value count, so a text that fits here
//! also fits whichever unit the server counts.
#![deny(clippy::indexing_slicing)]

use crate::composer::{parse_format_markup, scan_work};
use crate::composer_doc::{ComposerDoc, ComposerTag, DisjointRanges, DocSpan};
use unicode_segmentation::UnicodeSegmentation as _;

/// UTF-16 code units of `text`.
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Length (UTF-16 units) of `markup` once its formatting markers are
/// stripped — the text the server will count.
pub fn markup_text_units(markup: &str) -> usize {
    utf16_len(&parse_format_markup(markup).0)
}

/// How many units `markup` is over `limit` (0 when it fits). Cheap
/// early-out: parsing only removes characters, so a markup whose UTF-16
/// length fits cannot be over.
pub fn units_over_limit(markup: &str, limit: i32) -> usize {
    let limit = usize::try_from(limit.max(0)).unwrap_or(0);
    if limit == 0 || utf16_len(markup) <= limit {
        return 0;
    }
    markup_text_units(markup).saturating_sub(limit)
}

/// Break-point quality, mirroring the levels in tdesktop's `CutPart`
/// (paragraph break > line break > sentence end > clause end > space >
/// after a word separator).
fn break_level(prev: Option<char>, ch: char, next: Option<char>) -> Option<u8> {
    if ch == '\n' {
        return Some(if next == Some('\n') { 15 } else { 13 });
    }
    if ch.is_whitespace() {
        return Some(match prev {
            Some('.' | '!' | '?' | '…') => 10,
            Some(',' | ';' | ':') => 8,
            _ => 6,
        });
    }
    None
}

/// What a cut should stay out of. tdesktop `CutPart` breaks code, code blocks
/// and quotes freely and any other entity only when nothing else fits.
struct Cuts {
    spans: DisjointRanges,
    emoji: DisjointRanges,
}

impl Cuts {
    fn of(doc: &ComposerDoc) -> Self {
        let unbroken = doc
            .spans
            .iter()
            .filter(|span| {
                !span.tag.is_quote() && !matches!(span.tag, ComposerTag::Code | ComposerTag::Pre(_))
            })
            .map(|span| DocSpan::new(span.range.clone(), ComposerTag::Bold));
        let emoji = doc
            .emoji
            .iter()
            .map(|emoji| DocSpan::new(emoji.range.clone(), ComposerTag::Bold));
        Self {
            spans: DisjointRanges::of(unbroken),
            emoji: DisjointRanges::of(emoji),
        }
    }

    fn clean(&self, at: usize) -> bool {
        self.spans.around(at).is_none() && self.emoji.around(at).is_none()
    }

    /// `at`, or the start of the custom emoji it falls in when that is past
    /// `from`: an emoji cut in two would lose its picture.
    fn outside_emoji(&self, at: usize, from: usize) -> usize {
        self.emoji
            .around(at)
            .filter(|emoji| emoji.start > from)
            .map_or(at, |emoji| emoji.start)
    }
}

/// The last character boundary at or before `hard` in `text` from `from`.
/// `hard` itself when one character alone is wider than the limit.
fn whole_graphemes(text: &str, from: usize, hard: usize) -> usize {
    let part = text.get(from..hard).unwrap_or_default();
    // Read on past `hard`: only the text after it says whether it ends one.
    let rest = text.get(from..).unwrap_or_default();
    let ends = rest.grapheme_indices(true).map(|(rel, _)| rel);
    let last = ends.take_while(|&rel| rel <= part.len()).last();
    last.filter(|&rel| rel > 0).map_or(hard, |rel| from + rel)
}

enum Cut {
    At(usize),
    RestFits,
    /// A scalar wider than the limit, which can never fit.
    Stuck,
}

/// Where the part of `text` from `from` ends: the best line, sentence or word
/// break in the second half of the window (tdesktop `CutPart`), or the limit.
fn next_cut(text: &str, from: usize, limit: usize, cuts: &Cuts) -> Cut {
    let rest = text.get(from..).unwrap_or_default();
    let mut candidates: Vec<(u8, usize)> = Vec::new();
    let (mut units, mut hard, mut prev) = (0, from, None);
    let mut chars = rest.char_indices().peekable();
    while let Some((rel, ch)) = chars.next() {
        let at = from + rel;
        let next = chars.peek().map(|&(_, c)| c);
        if units > limit / 2
            && let Some(level) = break_level(prev, ch, next)
        {
            candidates.push((level, at));
        }
        units += ch.len_utf16();
        if units > limit {
            scan_work::add(rel);
            candidates.sort_by(|a, b| b.cmp(a));
            let best = || candidates.iter().map(|&(_, at)| at);
            let cut = best()
                .find(|&at| cuts.clean(at))
                .or_else(|| best().find(|&at| cuts.outside_emoji(at, from) == at))
                .unwrap_or_else(|| cuts.outside_emoji(whole_graphemes(text, from, hard), from));
            return if cut > from { Cut::At(cut) } else { Cut::Stuck };
        }
        hard = at + ch.len_utf8();
        prev = Some(ch);
    }
    scan_work::add(rest.len());
    Cut::RestFits
}

/// Composer markup cut into messages of at most `limit` units each, cutting
/// the parsed text as tdesktop's `CutPart` does, so formatting carries over a
/// cut and no marker is left behind. Whitespace at the seams is trimmed. Falls
/// back to a hard cut at the limit for text without any usable break.
#[derive(Debug, Default)]
pub struct SplitText {
    /// The input unchanged when it already fits, and nothing for blank input
    /// or a non-positive limit.
    pub parts: Vec<String>,
    doc: ComposerDoc,
    /// Where each part starts in the text of `doc`.
    starts: Vec<usize>,
}

impl SplitText {
    pub fn of(markup: &str, limit: i32) -> Self {
        let Ok(limit) = usize::try_from(limit) else {
            return Self::default();
        };
        let markup = markup.trim();
        if limit == 0 || markup.is_empty() {
            return Self::default();
        }
        let doc = ComposerDoc::from_markup(markup);
        if utf16_len(&doc.text) <= limit {
            return Self {
                parts: vec![markup.to_string()],
                doc,
                starts: vec![0],
            };
        }
        let cuts = Cuts::of(&doc);
        let text = doc.text.as_str();
        let code = doc
            .spans
            .iter()
            .filter(|span| matches!(span.tag, ComposerTag::Pre(_)))
            .map(|span| DocSpan::new(span.range.clone(), ComposerTag::Bold));
        let code = DisjointRanges::of(code);
        // Indentation is part of code: at most the line break goes there.
        let skip_space = |at: usize| {
            let rest = text.get(at..).unwrap_or_default();
            // A code block's blank tail would come back as literal fences.
            let code_left = code
                .around(at)
                .and_then(|block| text.get(at..block.end))
                .filter(|left| !left.trim().is_empty());
            if code_left.is_some() {
                return at + usize::from(rest.starts_with('\n'));
            }
            let end = text.len() - rest.trim_start().len();
            code.overlapping(&(at..end))
                .iter()
                .find(|block| block.start > at)
                .map_or(end, |block| block.start)
        };
        let mut ranges = Vec::new();
        let mut from = skip_space(0);
        while from < text.len() {
            match next_cut(text, from, limit, &cuts) {
                Cut::At(cut) => {
                    let head = text.get(from..cut).unwrap_or_default();
                    let kept = head.trim_end().len();
                    if kept > 0 {
                        ranges.push(from..from + kept);
                    }
                    from = skip_space(cut);
                }
                Cut::RestFits => {
                    let rest = text.get(from..).unwrap_or_default();
                    ranges.push(from..from + rest.trim_end().len());
                    break;
                }
                Cut::Stuck => break,
            }
        }
        let parts = doc
            .slices(&ranges)
            .iter()
            .map(ComposerDoc::to_final_markup)
            .collect();
        let starts = ranges.iter().map(|range| range.start).collect();
        Self { parts, doc, starts }
    }

    /// What is left after the first `sent` parts went out: tdesktop's `left`,
    /// the rest of the parsed text with its formatting and inner whitespace.
    pub fn left_after(&self, sent: usize) -> String {
        let Some(&start) = self.starts.get(sent) else {
            return String::new();
        };
        let range = start..self.doc.text.len();
        self.doc
            .slices(std::slice::from_ref(&range))
            .first()
            .map(ComposerDoc::to_final_markup)
            .unwrap_or_default()
    }
}

/// The parts of [`SplitText`] alone.
pub fn split_markup_text(markup: &str, limit: i32) -> Vec<String> {
    SplitText::of(markup, limit).parts
}

#[cfg(test)]
#[path = "text_split_scale_tests.rs"]
mod scale_tests;

#[cfg(test)]
mod tests {
    use super::{SplitText, markup_text_units, split_markup_text, units_over_limit, utf16_len};
    use crate::composer::parse_format_markup;
    use crate::composer_doc::{ComposerDoc, ComposerTag};

    #[test]
    fn what_is_left_keeps_its_seams_and_its_formatting() {
        let split = SplitText::of("aaaa bbbb\n\ncccc", 5);
        assert_eq!(split.parts, ["aaaa", "bbbb", "cccc"]);
        assert_eq!(split.left_after(1), "bbbb\n\ncccc");
        assert_eq!(split.left_after(2), "cccc");
        assert_eq!(split.left_after(3), "");

        let bold = format!("**{}**", "word ".repeat(10).trim_end());
        let split = SplitText::of(&bold, 20);
        assert!(split.parts.len() > 1);
        let left = crate::composer_doc::ComposerDoc::from_markup(&split.left_after(1));
        assert!(!left.text.contains('*'));
        assert_eq!(left.spans.len(), 1, "one bold span over the rest");
        assert_eq!(left.spans[0].range, 0..left.text.len());
    }

    #[test]
    fn a_hard_cut_keeps_a_flag_whole() {
        let text = format!("x{}", "🇺🇸".repeat(10));
        let parts = split_markup_text(&text, 16);
        assert_eq!(parts.concat(), text);
        for part in &parts {
            let halves = part
                .chars()
                .filter(|c| ('\u{1F1E6}'..='\u{1F1FF}').contains(c))
                .count();
            assert!(halves % 2 == 0, "a flag cut in two: {parts:?}");
        }
    }

    #[test]
    fn a_hard_cut_keeps_a_combining_mark_with_its_letter() {
        let text = format!("x{}", "e\u{301}".repeat(20));
        let parts = split_markup_text(&text, 16);
        assert_eq!(parts.concat(), text);
        for part in parts.iter().skip(1) {
            assert_ne!(part.chars().next(), Some('\u{301}'), "{parts:?}");
        }
    }

    #[test]
    fn a_character_wider_than_the_limit_is_still_cut() {
        let text = format!("a{}b", "\u{301}".repeat(20));
        let parts = split_markup_text(&text, 8);
        assert_eq!(parts.concat(), text);
        assert!(parts.len() > 1);
    }

    #[test]
    fn a_cut_inside_a_code_block_keeps_the_next_line_indented() {
        let code = "fn f() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n}";
        let parts = split_markup_text(&format!("```\n{code}\n```"), 30);
        assert!(parts.len() > 1);
        let texts: Vec<String> = parts
            .iter()
            .map(|p| ComposerDoc::from_markup(p).text)
            .collect();
        assert_eq!(texts.join("\n"), code);
    }

    #[test]
    fn a_code_block_after_a_cut_keeps_its_first_indent() {
        let words = "word ".repeat(6);
        let parts = split_markup_text(&format!("{words}\n```\n    x = 1\n```"), 32);
        let last = parts.last().map(|part| ComposerDoc::from_markup(part).text);
        assert_eq!(last.as_deref(), Some("    x = 1"), "{parts:?}");
    }

    #[test]
    fn short_text_is_untouched() {
        assert_eq!(split_markup_text("hello there", 4096), vec!["hello there"]);
        assert_eq!(units_over_limit("hello", 4096), 0);
    }

    #[test]
    fn counts_utf16_units_after_markup() {
        assert_eq!(utf16_len("a😀"), 3);
        assert_eq!(markup_text_units("**bold** x"), 6);
        assert_eq!(units_over_limit("**bold** x", 4), 2);
    }

    #[test]
    fn splits_at_word_boundaries_within_the_limit() {
        let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa";
        let parts = split_markup_text(text, 20);
        assert!(parts.len() >= 3);
        for part in &parts {
            assert!(markup_text_units(part) <= 20, "{part:?}");
        }
        assert_eq!(parts.join(" "), text);
    }

    #[test]
    fn prefers_paragraph_breaks() {
        let text = format!("{}\n\n{}", "a".repeat(30), "b ".repeat(10).trim());
        let parts = split_markup_text(&text, 40);
        assert_eq!(parts[0], "a".repeat(30));
        assert!(parts[1].starts_with('b'));
    }

    #[test]
    fn hard_cuts_text_without_breaks() {
        let parts = split_markup_text(&"x".repeat(25), 10);
        assert_eq!(
            parts.iter().map(String::len).collect::<Vec<_>>(),
            vec![10, 10, 5]
        );
    }

    #[test]
    fn never_splits_a_surrogate_pair_or_scalar() {
        let parts = split_markup_text(&"😀".repeat(9), 5);
        for part in &parts {
            assert!(utf16_len(part) <= 5);
        }
        assert_eq!(parts.concat(), "😀".repeat(9));
    }

    #[test]
    fn keeps_a_bold_span_whole_when_a_clean_seam_exists() {
        let text = "one two three **bold words here** four five six seven eight";
        let parts = split_markup_text(text, 30);
        assert!(parts.len() >= 2);
        for part in &parts {
            let opens = part.matches("**").count();
            assert!(opens % 2 == 0, "split inside a span: {part:?}");
        }
    }

    #[test]
    fn a_long_quote_stays_quoted_on_both_sides_of_a_cut() {
        let text = (0..12)
            .map(|i| format!("> quoted line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let parts = split_markup_text(&text, 40);
        assert!(parts.len() >= 2);
        for part in &parts {
            assert!(part.lines().all(|line| line.starts_with("> ")), "{part:?}");
        }
    }

    #[test]
    fn a_link_at_the_limit_stays_whole() {
        let link = "[a link](https://example.com/some/long/path)";
        let text = format!("one two three four five six {link} and then more words");
        let parts = split_markup_text(&text, 30);
        assert!(parts.iter().any(|part| part.contains(link)), "{parts:?}");
    }

    #[test]
    fn parts_fit_and_no_text_is_lost() {
        let line = "a **bold run** with `code`, a [link](https://t.me/x) and _more_ words.";
        let text = vec![line; 200].join("\n");
        let parts = split_markup_text(&text, 256);
        assert!(parts.len() > 1);
        for part in &parts {
            assert!(markup_text_units(part) <= 256, "{part:?}");
        }
        let squashed = |text: &str| text.split_whitespace().collect::<String>();
        let parsed = |text: &str| parse_format_markup(text).0;
        let joined: String = parts.iter().map(|part| parsed(part)).collect();
        assert_eq!(squashed(&joined), squashed(&parsed(&text)));
    }

    #[test]
    fn a_span_longer_than_the_limit_stays_formatted_on_both_sides() {
        let text = format!("**{}**", "word ".repeat(30).trim());
        let parts = split_markup_text(&text, 40);
        assert!(parts.len() > 1);
        for part in &parts {
            let doc = ComposerDoc::from_markup(part);
            assert!(!doc.text.contains('*'), "{part:?}");
            assert_eq!(doc.spans.len(), 1, "{part:?}");
        }
    }

    #[test]
    fn a_code_block_longer_than_the_limit_keeps_its_language() {
        let text = format!("```rust\n{}\n```", "let a = 1;\n".repeat(20).trim());
        let parts = split_markup_text(&text, 50);
        assert!(parts.len() > 1);
        for part in &parts {
            let doc = ComposerDoc::from_markup(part);
            assert!(!doc.text.contains('`'), "{part:?}");
            assert_eq!(
                doc.spans.first().map(|span| &span.tag),
                Some(&ComposerTag::Pre("rust".into()))
            );
        }
    }

    #[test]
    fn a_hard_cut_leaves_a_custom_emoji_whole() {
        let text = format!("{}![long label](tg://emoji?id=7)", "x".repeat(16));
        let parts = split_markup_text(&text, 20);
        assert_eq!(parts.len(), 2);
        assert_eq!(ComposerDoc::from_markup(&parts[1]).emoji.len(), 1);
    }

    #[test]
    fn parts_read_as_the_whole_does() {
        let mut random = crate::composer_doc::Random::new(0x2545_f491_4f6c_dd1d);
        let mut failed = Vec::new();
        for _ in 0..24_000 {
            let pieces = 1 + random.below(40);
            let markup = random.markup(pieces);
            let limit = [16, 33, 64, 100][random.below(4)];
            let parts = split_markup_text(&markup, limit);
            let whole = tagged_chars(&ComposerDoc::from_markup(markup.trim()));
            let joined: Vec<_> = parts
                .iter()
                .flat_map(|part| tagged_chars(&ComposerDoc::from_markup(part)))
                .collect();
            let too_long = parts
                .iter()
                .any(|part| markup_text_units(part) > limit as usize);
            if too_long || joined != whole {
                failed.push(format!("{limit} {markup:?}\n  {parts:?}"));
            }
        }
        let count = failed.len();
        failed.truncate(6);
        assert!(count == 0, "{count} failed\n{}", failed.join("\n"));
    }

    fn tagged_chars(doc: &ComposerDoc) -> Vec<(char, Vec<String>)> {
        doc.text
            .char_indices()
            .filter(|(_, ch)| !ch.is_whitespace())
            .map(|(at, ch)| {
                let mut tags: Vec<&ComposerTag> = doc
                    .spans
                    .iter()
                    .filter(|span| span.range.contains(&at))
                    .map(|span| &span.tag)
                    .collect();
                let block = tags.iter().find(|tag| matches!(tag, ComposerTag::Pre(_)));
                if let Some(&block) = block {
                    tags = vec![block];
                }
                let mut tags: Vec<String> = tags.iter().map(|tag| tag.to_tag()).collect();
                tags.sort();
                (ch, tags)
            })
            .collect()
    }

    #[test]
    fn a_cut_that_changes_how_a_part_reads_still_fits() {
        let texts = [
            "`a`b[label](https://t.me/a)c**d**e**f**g`h[label](https://t.me/a)i`j".repeat(6),
            "one two\n> \n> three four\n> \nfive six\n> ".repeat(6),
        ];
        for text in &texts {
            for limit in 8..=128 {
                for part in split_markup_text(text, limit) {
                    let units = markup_text_units(&part);
                    assert!(units <= limit as usize, "{limit}: {part:?}");
                }
            }
        }
    }

    #[test]
    fn blank_or_zero_limit_yields_nothing() {
        assert!(split_markup_text("   ", 10).is_empty());
        assert!(split_markup_text("abc", 0).is_empty());
    }
}
