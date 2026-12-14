//! What a language pack id says about its language. Telegram has no
//! official Chinese desktop pack, so Chinese is told from the ids of
//! community packs (`zhcncc`, `classic-zh-cn`, `zh-hans-beta`,
//! `zh-hant-raw`), and unofficial packs carry `-raw` or `-beta` after the
//! id of the language they translate.

use super::key_table::OVERLAYS;

/// The script of a Chinese pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chinese {
    Simplified,
    /// Traditional as written in Taiwan.
    Traditional,
    /// Traditional as written in Hong Kong and Macau.
    HongKong,
}

/// The script and region tags a Chinese id may carry after its `zh`.
const CHINESE_TAGS: [&str; 7] = ["hans", "hant", "cn", "sg", "tw", "hk", "mo"];

/// The script of `pack_id` when it names a Chinese pack: one of its
/// `-`/`_` separated tokens is `zh` (the tokens after it are its tags:
/// `zh-hant-raw`, `classic-zh-tw`) or `zh` run together with a tag
/// (`zhcncc`, `zhtw`, `zhhant`). A token that merely starts with `zh`
/// (`zhuk`) or holds it inside (`kozhanov`) is not Chinese.
pub fn chinese(pack_id: &str) -> Option<Chinese> {
    let id = pack_id.to_ascii_lowercase().replace('_', "-");
    let mut tokens = id.split('-');
    while let Some(token) = tokens.next() {
        let Some(rest) = token.strip_prefix("zh") else {
            continue;
        };
        if rest.is_empty() {
            return Some(script_of(tokens));
        }
        let mut tags = run_together_tags(rest).peekable();
        if tags.peek().is_some() {
            return Some(script_of(tags.chain(tokens)));
        }
    }
    None
}

/// The tags that open `rest`, the part of a token after its `zh`: `cncc`
/// gives `cn`, `hanthk` gives `hant` and `hk`.
fn run_together_tags<'a>(mut rest: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    std::iter::from_fn(move || {
        let tag = CHINESE_TAGS
            .into_iter()
            .find(|tag| rest.starts_with(tag))?;
        rest = rest.strip_prefix(tag).unwrap_or_default();
        Some(tag)
    })
}

/// The script the tags after a `zh` name: Simplified unless they say
/// Traditional (`hant`, `tw`) or Hong Kong and Macau (`hk`, `mo`);
/// `hans` wins over a region.
fn script_of<'a>(tags: impl Iterator<Item = &'a str>) -> Chinese {
    let mut script = Chinese::Simplified;
    for tag in tags {
        match tag {
            "hans" => return Chinese::Simplified,
            "hk" | "mo" => script = Chinese::HongKong,
            "hant" | "tw" if script == Chinese::Simplified => script = Chinese::Traditional,
            _ => {}
        }
    }
    script
}

/// The shipped overlay (`lang/<code>/`) for `pack_id`: the pack's own code
/// when Quill has one, else the language it translates (`ru-raw` → `ru`,
/// `zhcncc` → `zh-hans`, `zh-tw` → `zh-hant`).
pub(super) fn overlay_code(pack_id: &str) -> Option<&'static str> {
    if pack_id.is_empty() {
        return None;
    }
    let id = pack_id.to_ascii_lowercase();
    let shipped = |code: &str| {
        OVERLAYS
            .iter()
            .find(|(lang, _)| *lang == code)
            .map(|(lang, _)| *lang)
    };
    shipped(&id).or_else(|| shipped(language_of(&id)))
}

/// The language a lowercase pack id translates.
fn language_of(id: &str) -> &str {
    // Every Chinese id that names a script gets that script's overlay, so a
    // community pack (`zhcncc`, `zh-tw`, `zh-hant-raw`) is translated even
    // when its own id is not one Quill ships. Hong Kong and Macau read the
    // Traditional overlay too: one set of Traditional wording beats English.
    match chinese(id) {
        Some(Chinese::Simplified) => return "zh-hans",
        Some(Chinese::Traditional | Chinese::HongKong) => return "zh-hant",
        None => {}
    }
    id.strip_suffix("-raw")
        .or_else(|| id.strip_suffix("-beta"))
        .unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::prefs::{LanguageChoice, build_snapshot};
    use crate::lang::{PackValue, parse};

    /// A `qll_*` key of the zh-hans overlay and its translation.
    fn zh_hans_sample() -> (String, String) {
        let text = OVERLAYS
            .iter()
            .find(|(lang, _)| *lang == "zh-hans")
            .map(|(_, text)| *text)
            .expect("the zh-hans overlay ships");
        let entry = parse::parse_strings(text)
            .expect("the zh-hans overlay parses")
            .into_iter()
            .find(|entry| parse::split_plural(&entry.key).1.is_none())
            .expect("the zh-hans overlay has an ordinary key");
        (entry.key, entry.value)
    }

    /// A `qll_*` key of the zh-hant overlay and its translation.
    fn zh_hant_sample() -> (String, String) {
        let text = OVERLAYS
            .iter()
            .find(|(lang, _)| *lang == "zh-hant")
            .map(|(_, text)| *text)
            .expect("the zh-hant overlay ships");
        let entry = parse::parse_strings(text)
            .expect("the zh-hant overlay parses")
            .into_iter()
            .find(|entry| parse::split_plural(&entry.key).1.is_none())
            .expect("the zh-hant overlay has an ordinary key");
        (entry.key, entry.value)
    }

    /// `key`'s value in a pack with no Telegram strings: the overlay's, or
    /// `None` when English shows.
    fn value_in(pack_id: &str, base_pack_id: &str, key: &str) -> Option<PackValue> {
        let choice = LanguageChoice {
            pack_id: pack_id.into(),
            base_pack_id: base_pack_id.into(),
            plural_code: "zh".into(),
            ..Default::default()
        };
        build_snapshot(&choice, &[], &[])
            .entries()
            .into_iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    #[test]
    fn simplified_chinese_packs_load_the_zh_hans_overlay() {
        let (key, value) = zh_hans_sample();
        for (pack, base) in [
            ("zh-hans", ""),
            ("zh-hans-beta", "zh-hans-raw"),
            ("zh-hans-raw", ""),
            ("zh-CN", ""),
            ("zhcncc", ""),
            ("classic-zh-cn", ""),
        ] {
            assert_eq!(overlay_code(pack), Some("zh-hans"), "{pack}");
            assert_eq!(
                value_in(pack, base, &key),
                Some(PackValue::Ordinary(value.clone())),
                "{pack}"
            );
        }
    }

    #[test]
    fn traditional_chinese_packs_load_the_zh_hant_overlay() {
        let (key, value) = zh_hant_sample();
        for (pack, base) in [
            ("zh-hant", ""),
            ("zh-hant-raw", ""),
            ("zh-hant-beta", "zh-hant-raw"),
            ("zh-tw", ""),
            ("zh-HK", ""),
            ("zh-mo", ""),
            ("zh-hant-hk", ""),
            ("zhtw", ""),
            ("zhhant-raw", ""),
            ("classic-zh-tw", ""),
            ("zhtwcc", "zh-hant-raw"),
        ] {
            assert_eq!(overlay_code(pack), Some("zh-hant"), "{pack}");
            assert_eq!(
                value_in(pack, base, &key),
                Some(PackValue::Ordinary(value.clone())),
                "{pack}"
            );
        }
    }

    #[test]
    fn a_traditional_pack_never_takes_the_simplified_overlay() {
        let (_, hans) = zh_hans_sample();
        let (key, hant) = zh_hant_sample();
        assert_ne!(hans, hant, "the two overlays translate {key} alike");
        for pack in ["zh-tw", "zh-hant", "zh-hk"] {
            assert_ne!(
                value_in(pack, "", &key),
                Some(PackValue::Ordinary(hans.clone())),
                "{pack}"
            );
        }
    }

    #[test]
    fn unofficial_packs_use_their_language_overlay() {
        for (pack, code) in [
            ("ru", Some("ru")),
            ("ru-raw", Some("ru")),
            ("it-beta", Some("it")),
            ("IT", Some("it")),
            ("ja-beta", None),
            ("he-raw", None),
            ("", None),
        ] {
            assert_eq!(overlay_code(pack), code, "{pack}");
        }
    }

    #[test]
    fn chinese_scripts_follow_the_pack_id() {
        use Chinese::{HongKong, Simplified, Traditional};
        for (pack, script, overlay) in [
            ("zh-hans", Some(Simplified), Some("zh-hans")),
            ("zh-hans-raw", Some(Simplified), Some("zh-hans")),
            ("zh-hans-beta", Some(Simplified), Some("zh-hans")),
            ("zh", Some(Simplified), Some("zh-hans")),
            ("zh-cn", Some(Simplified), Some("zh-hans")),
            ("zh_CN", Some(Simplified), Some("zh-hans")),
            ("zh-sg", Some(Simplified), Some("zh-hans")),
            ("zhcn", Some(Simplified), Some("zh-hans")),
            ("zhcncc", Some(Simplified), Some("zh-hans")),
            ("zhhans", Some(Simplified), Some("zh-hans")),
            ("classic-zh-cn", Some(Simplified), Some("zh-hans")),
            ("zh-hans-hk", Some(Simplified), Some("zh-hans")),
            ("zh-hant", Some(Traditional), Some("zh-hant")),
            ("zh-hant-raw", Some(Traditional), Some("zh-hant")),
            ("zh-hant-beta", Some(Traditional), Some("zh-hant")),
            ("zh-tw", Some(Traditional), Some("zh-hant")),
            ("zh_TW", Some(Traditional), Some("zh-hant")),
            ("zh-hant-tw", Some(Traditional), Some("zh-hant")),
            ("zhtw", Some(Traditional), Some("zh-hant")),
            ("zhtw-raw", Some(Traditional), Some("zh-hant")),
            ("zhhant", Some(Traditional), Some("zh-hant")),
            ("zhhant-beta", Some(Traditional), Some("zh-hant")),
            ("classic-zh-tw", Some(Traditional), Some("zh-hant")),
            ("classic-zh-hant", Some(Traditional), Some("zh-hant")),
            ("zh-hk", Some(HongKong), Some("zh-hant")),
            ("zh-mo", Some(HongKong), Some("zh-hant")),
            ("zh-hant-hk", Some(HongKong), Some("zh-hant")),
            ("zh-hant-mo-raw", Some(HongKong), Some("zh-hant")),
            ("zhhk", Some(HongKong), Some("zh-hant")),
            ("zhhanthk", Some(HongKong), Some("zh-hant")),
            ("zhhantcc", Some(Traditional), Some("zh-hant")),
            ("zhtwcc", Some(Traditional), Some("zh-hant")),
            ("zh-hans-tw", Some(Simplified), Some("zh-hans")),
            ("classic-zh-hk", Some(HongKong), Some("zh-hant")),
            ("ru", None, Some("ru")),
            ("zhuk", None, None),
            ("kozhanov", None, None),
            ("druzhba", None, None),
            ("kozhemyaka", None, None),
            ("my-zhukovsky-pack", None, None),
            ("kazakh-hk", None, None),
            ("ozh-tw", None, None),
            ("", None, None),
        ] {
            assert_eq!(chinese(pack), script, "{pack}");
            assert_eq!(overlay_code(pack), overlay, "{pack}");
        }
    }
}
