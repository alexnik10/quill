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

/// The script of `pack_id` when it names a Chinese pack. Traditional ids
/// (`zh-hant*`, `zh-tw`, `zh-hk`, `zh-mo`) are checked before the generic
/// `zh` that every Chinese id contains.
pub fn chinese(pack_id: &str) -> Option<Chinese> {
    let id = pack_id.to_ascii_lowercase().replace('_', "-");
    let has = |part: &str| id.contains(part);
    if has("zh-hant") || has("zh-tw") || has("zh-hk") || has("zh-mo") {
        let hong_kong = id
            .split('-')
            .any(|segment| segment == "hk" || segment == "mo");
        return Some(if hong_kong {
            Chinese::HongKong
        } else {
            Chinese::Traditional
        });
    }
    has("zh").then_some(Chinese::Simplified)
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
        Some(Chinese::Traditional) => return "zh-hant",
        Some(Chinese::HongKong) => return "zh-hant",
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
        for (pack, script) in [
            ("zhcncc", Some(Chinese::Simplified)),
            ("zh_CN", Some(Chinese::Simplified)),
            ("zh-hant-raw", Some(Chinese::Traditional)),
            ("zh-tw", Some(Chinese::Traditional)),
            ("zh-hant-hk", Some(Chinese::HongKong)),
            ("zh-mo", Some(Chinese::HongKong)),
            ("ru", None),
        ] {
            assert_eq!(chinese(pack), script, "{pack}");
        }
    }
}
