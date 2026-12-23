//! The flags Windows' emoji font lacks (docs/decisions/windows-flags.md):
//! a flags-only color font and the sequences in a text it has a flag for.
//! Text engines draw exactly those ranges with it and leave every other
//! character, other emoji included, to the system's fonts.

mod codes;

use std::ops::Range;

/// The font's family name, unlike any installed font's.
pub const FAMILY: &str = "Quill Flags";

/// Twemoji flags as a COLRv0 OpenType font (CC-BY 4.0, `assets/LICENSE.txt`).
pub const FONT: &[u8] = include_bytes!("../assets/QuillFlags.ttf");

const BLACK_FLAG: char = '\u{1F3F4}';
const CANCEL_TAG: char = '\u{E007F}';
/// One for each of [`codes::SUBDIVISIONS`], in its order: domino tiles, which
/// have the black flag's bidi class (ON) and UTF-16 length and are no part of
/// any flag sequence. `scripts/build-flag-font.py` maps the same ones.
const STAND_INS: [char; 3] = ['\u{1F030}', '\u{1F031}', '\u{1F032}'];

fn region_letter(c: char) -> Option<char> {
    let offset = u32::from(c).checked_sub(0x1F1E6)?;
    let offset = u8::try_from(offset).ok().filter(|offset| *offset < 26)?;
    Some(char::from(b'A' + offset))
}

fn has_region(first: char, second: char) -> bool {
    codes::REGIONS
        .binary_search_by(|code| code.chars().cmp([first, second]))
        .is_ok()
}

/// The length in bytes of the subdivision flag `rest` starts with, given
/// that the black flag is already consumed: tags, then the cancel tag.
fn subdivision_len(rest: &str) -> Option<usize> {
    let mut code = String::new();
    for c in rest.chars() {
        if c == CANCEL_TAG {
            let len = code.len() * c.len_utf8() + c.len_utf8();
            return codes::SUBDIVISIONS
                .binary_search(&code.as_str())
                .is_ok()
                .then_some(len);
        }
        let tag = u32::from(c).checked_sub(0xE0000)?;
        let tag = u8::try_from(tag)
            .ok()
            .map(char::from)
            .filter(|tag| tag.is_ascii_lowercase() || tag.is_ascii_digit())?;
        // Unicode subdivision codes are at most seven characters.
        if code.len() == 7 {
            return None;
        }
        code.push(tag);
    }
    None
}

/// For a subdivision flag, the font's stand-in code point for it, to be
/// shaped in the black flag's place: DirectWrite drops tag characters before
/// shaping, so the sequence alone never becomes the flag. It takes as many
/// UTF-16 units as U+1F3F4, so no text position moves, and reads in the same
/// direction, so two flags keep their order in right-to-left text.
pub fn stand_in(flag: &str) -> Option<char> {
    let code: String = flag
        .strip_prefix(BLACK_FLAG)?
        .strip_suffix(CANCEL_TAG)?
        .chars()
        .filter_map(|tag| char::from_u32(u32::from(tag).checked_sub(0xE0000)?))
        .collect();
    let index = codes::SUBDIVISIONS.binary_search(&code.as_str()).ok()?;
    STAND_INS.get(index).copied()
}

/// What an avatar takes as `word`'s initial: its first character, or the
/// whole flag it starts with, since half of one reads as a letter.
pub fn initial(word: &str) -> &str {
    let len = match flag_ranges(word).first() {
        Some(flag) if flag.start == 0 => flag.end,
        _ => word.chars().next().map_or(0, char::len_utf8),
    };
    word.get(..len).unwrap_or_default()
}

/// Byte ranges of the flag sequences in `text` the font draws, in order.
/// Regional indicators pair from the start of their run, as grapheme
/// segmentation pairs them, so a pair that is no flag stays two letters and
/// does not shift the pairs after it.
pub fn flag_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    // Every flag starts at U+1F1E6 or later, above all ASCII.
    if text.is_ascii() {
        return ranges;
    }
    // A regional indicator still waiting for its pair.
    let mut open: Option<(usize, char)> = None;
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if let Some(letter) = region_letter(c) {
            match open.take() {
                Some((start, first)) => {
                    if has_region(first, letter) {
                        ranges.push(start..at + c.len_utf8());
                    }
                }
                None => open = Some((at, letter)),
            }
            continue;
        }
        open = None;
        if c != BLACK_FLAG {
            continue;
        }
        let after = at + c.len_utf8();
        if let Some(len) = text.get(after..).and_then(subdivision_len) {
            ranges.push(at..after + len);
            // Skip the tags and the cancel tag just taken.
            for (next, tag) in chars.by_ref() {
                if tag == CANCEL_TAG {
                    debug_assert_eq!(next + tag.len_utf8(), after + len);
                    break;
                }
            }
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_bidi::bidi_class;

    const ENGLAND: &str = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";

    fn found(text: &str) -> Vec<&str> {
        flag_ranges(text)
            .into_iter()
            .filter_map(|range| text.get(range))
            .collect()
    }

    #[test]
    fn every_flag_in_the_emoji_list_is_covered() {
        let list = include_str!("../../../assets/emoji/emoji-17.tsv");
        let flags: Vec<&str> = list
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let (group, emoji, name) = (fields.next()?, fields.next()?, fields.next()?);
                (group == "Flags" && name.starts_with("flag: ")).then_some(emoji)
            })
            .collect();
        assert_eq!(flags.len(), 262);
        for flag in flags {
            assert_eq!(found(flag), [flag]);
        }
    }

    #[test]
    fn each_subdivision_flag_has_its_own_stand_in_like_the_black_flag() {
        assert_eq!(codes::SUBDIVISIONS.len(), STAND_INS.len());
        let tags = |code: &str| -> String {
            code.chars()
                .filter_map(|c| char::from_u32(0xE0000 + u32::from(c)))
                .collect()
        };
        for (index, code) in ["gbeng", "gbsct", "gbwls"].into_iter().enumerate() {
            let flag = format!("{BLACK_FLAG}{}{CANCEL_TAG}", tags(code));
            let stand_in = stand_in(&flag).unwrap();
            assert_eq!(Some(&stand_in), STAND_INS.get(index));
            assert_eq!(bidi_class(stand_in), bidi_class(BLACK_FLAG));
            assert_eq!(stand_in.len_utf16(), BLACK_FLAG.len_utf16());
        }
        assert_eq!(stand_in("🇦🇱"), None);
        assert_eq!(stand_in("🏴"), None);
    }

    #[test]
    fn an_initial_is_a_character_or_a_whole_flag() {
        assert_eq!(initial("Albania"), "A");
        assert_eq!(initial("🇦🇱Team"), "🇦🇱");
        assert_eq!(initial("😀"), "😀");
        assert_eq!(initial(""), "");
    }

    #[test]
    fn flags_are_found_among_other_text() {
        assert_eq!(found("a🇦🇱🇦🇴b 🇦🇶"), ["🇦🇱", "🇦🇴", "🇦🇶"]);
        assert_eq!(found(&format!("x{ENGLAND}y🇺🇸")), [ENGLAND, "🇺🇸"]);
    }

    #[test]
    fn everything_else_is_left_to_the_system() {
        // Plain text, other emoji, other flags and a lone letter.
        for text in ["ALAOAQ", "😀👨‍👩‍👧", "🏴🏴‍☠️🏳️‍🌈🏁", "🇦", ""]
        {
            assert_eq!(found(text), Vec::<&str>::new(), "{text}");
        }
        // A tag sequence for a region with no flag.
        assert!(found("\u{1F3F4}\u{E0075}\u{E0073}\u{E007F}").is_empty());
    }

    #[test]
    fn a_pair_that_is_no_flag_does_not_shift_the_next_one() {
        // AB is no region; AL after it still pairs A with L.
        assert_eq!(found("🇦🇧🇦🇱"), ["🇦🇱"]);
    }
}
