//! Markdown typed into an edit (tdesktop `HistoryWidget::prepareTextForEditMsg`,
//! `getTextWithAppliedMarkdown`): markers added to the message are read as in
//! a new one, markers that were already in it stay text.
//!
//! The field's own formatting is kept as it is. Its text is parsed with an
//! escape before every marker character that was there before (or sits in
//! code), and the field's ranges move to where their characters landed.

use super::FormattedText;
use super::edit_marks::MARKERS;
use super::formatted::parsed_kind;
use super::markup_boundary::ESCAPE;
use super::markup_parser::parse_format_markup_mapped;
use crate::text::{TextEntity, TextEntityKind};
use std::ops::Range;

/// `field` (what the composer holds) with the markdown typed since the edit
/// started applied. `old` says of each marker character of its text, in
/// order, whether the message had it (`MessageMarks`).
pub fn apply_typed_markdown(field: &FormattedText, old: &[bool]) -> FormattedText {
    let found: Vec<usize> = field
        .text
        .char_indices()
        .filter(|(_, ch)| MARKERS.contains(ch))
        .map(|(at, _)| at)
        .collect();
    let typed = |index: usize| !old.get(index).copied().unwrap_or(false);
    if !(0..found.len()).any(typed) {
        return field.clone();
    }
    let literal: Vec<Range<usize>> = field
        .entities
        .iter()
        .filter(|entity| {
            matches!(
                entity.kind,
                TextEntityKind::Code
                    | TextEntityKind::Pre
                    | TextEntityKind::PreCode { .. }
                    | TextEntityKind::CustomEmoji { .. }
            )
        })
        .map(|entity| entity.utf8_start..entity.utf8_end)
        .collect();
    let mut markup = String::with_capacity(field.text.len());
    // Where each escape went, as an offset into the field's text.
    let mut escapes = Vec::new();
    let mut index = 0;
    for (at, ch) in field.text.char_indices() {
        if MARKERS.contains(&ch) {
            if !typed(index) || literal.iter().any(|range| range.contains(&at)) {
                markup.push(ESCAPE);
                escapes.push(at);
            }
            index += 1;
        }
        markup.push(ch);
    }
    let (text, parsed, sources) = parse_format_markup_mapped(&markup);
    let moved = |at: usize| {
        let in_markup = at + escapes.partition_point(|&escape| escape < at) * ESCAPE.len_utf8();
        let next = sources.partition_point(|&(_, source)| source < in_markup);
        sources.get(next).map_or(text.len(), |&(out, _)| out)
    };
    let entities = field
        .entities
        .iter()
        .map(|entity| TextEntity {
            utf8_start: moved(entity.utf8_start),
            utf8_end: moved(entity.utf8_end),
            kind: entity.kind.clone(),
        })
        .chain(parsed.into_iter().filter_map(|entity| {
            let range = entity.bytes.clone();
            Some(TextEntity {
                utf8_start: range.start,
                utf8_end: range.end,
                kind: parsed_kind(entity)?,
            })
        }))
        .filter(|entity| entity.utf8_start < entity.utf8_end)
        .collect();
    FormattedText::new(text, entities).canonical()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composer::MessageMarks;
    use TextEntityKind as K;

    /// `field` typed or pasted over `original` in one go.
    fn over(original: &str, field: &FormattedText) -> FormattedText {
        let marks = MessageMarks::new(original);
        apply_typed_markdown(field, &marks.flags(&field.text, field.text.len()))
    }

    fn applied(original: &str, field: &str) -> (String, Vec<(String, K)>) {
        let out = over(original, &FormattedText::new(field, Vec::new()));
        let entities = out
            .entities
            .iter()
            .map(|e| {
                let part = out.text.get(e.utf8_start..e.utf8_end).unwrap_or_default();
                (part.to_string(), e.kind.clone())
            })
            .collect();
        (out.text, entities)
    }

    fn bold(part: &str) -> (String, K) {
        (part.to_string(), K::Bold)
    }

    #[test]
    fn markers_already_there_stay_and_added_ones_are_read() {
        assert_eq!(
            applied("**a**", "**a** **x**"),
            ("**a** x".into(), vec![bold("x")])
        );
        assert_eq!(
            applied("**a**", "**x** **a**"),
            ("x **a**".into(), vec![bold("x")])
        );
        assert_eq!(
            applied("one **a** two", "**one** **a** **two**"),
            ("one **a** two".into(), vec![bold("one"), bold("two")])
        );
        assert_eq!(
            applied("**a**", "**a**, more"),
            ("**a**, more".into(), vec![])
        );
        assert_eq!(
            applied("a b c", "a **b** c"),
            ("a b c".into(), vec![bold("b")])
        );
        assert_eq!(
            applied("say **a**", "say **a** and *b*"),
            ("say **a** and b".into(), vec![("b".into(), K::Italic)])
        );
    }

    #[test]
    fn wrapping_an_old_marker_reads_only_the_new_one() {
        assert_eq!(applied("2*3", "**2*3**"), ("2*3".into(), vec![bold("2*3")]));
    }

    #[test]
    fn field_formatting_moves_with_its_text() {
        let field = FormattedText::new(
            "**a** b",
            vec![TextEntity {
                utf8_start: 6,
                utf8_end: 7,
                kind: K::Italic,
            }],
        );
        let out = over("a b", &field);
        assert_eq!(out.text, "a b");
        let ranges: Vec<_> = out
            .entities
            .iter()
            .map(|e| (e.utf8_start..e.utf8_end, e.kind.clone()))
            .collect();
        assert_eq!(ranges, [(0..1, K::Bold), (2..3, K::Italic)]);
    }

    /// The review's examples: a word changed on both sides.
    #[test]
    fn markers_stay_text_when_both_sides_change() {
        for (original, field) in [
            ("(**note**)", "[**note**]"),
            ("(__init__)", "[__init__]"),
            ("\"**note**\"", "'**note**'"),
            ("a,**b**,c", "x,**b**,z"),
        ] {
            let out = over(original, &FormattedText::new(field, Vec::new()));
            assert_eq!(out, FormattedText::new(field, Vec::new()), "{original}");
        }
    }

    #[test]
    fn a_long_message_keeps_its_markers() {
        let original = vec!["        f(**a**)"; 200].join("\n");
        let mut field = original.clone();
        field.replace_range(8..9, "g");
        let last = field.rfind('f').expect("a letter");
        field.replace_range(last..last + 1, "g");
        let out = over(&original, &FormattedText::new(field.clone(), Vec::new()));
        assert_eq!(out, FormattedText::new(field, Vec::new()));
    }

    #[test]
    fn an_untouched_message_is_left_alone() {
        for text in ["**a**", "> q", "[x](https://e.com)", "```\nc\n```"] {
            assert_eq!(applied(text, text), (text.into(), vec![]));
        }
    }
}
