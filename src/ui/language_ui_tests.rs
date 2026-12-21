use super::{LanguageLists, language_rows};
use quill::lang::prefs::LanguageChoice;
use quill::telegram::envelope::LanguagePackInfoData;

fn official(id: &str, name: &str, native: &str) -> LanguagePackInfoData {
    LanguagePackInfoData {
        id: id.into(),
        base_language_pack_id: String::new(),
        name: name.into(),
        native_name: native.into(),
        plural_code: id.into(),
        is_official: true,
        is_rtl: false,
        is_beta: false,
        is_installed: false,
        total_string_count: 0,
        translated_string_count: 0,
    }
}

fn custom(id: &str, name: &str) -> LanguageChoice {
    LanguageChoice {
        pack_id: id.into(),
        name: name.into(),
        native_name: name.into(),
        ..Default::default()
    }
}

#[test]
fn recent_unofficial_packs_come_first_and_search_folds_diacritics() {
    let list = [
        official("en", "English", "English"),
        official("pt-br", "Portuguese (Brazil)", "Português (Brasil)"),
    ];
    let recent = [
        custom("x-old", "Old Custom"),
        custom("x-pirate", "Pirate"),
        custom("pt-br", "dup"),
    ];
    let LanguageLists {
        recent: top,
        official: rest,
        ..
    } = language_rows(&list, &[], &recent, "x-pirate", "");
    // Official ids never repeat in the recent section; the current is first.
    let ids: Vec<&str> = top.iter().map(|r| r.info.id.as_str()).collect();
    assert_eq!(ids, ["x-pirate", "x-old"]);
    assert_eq!(rest.len(), 2);

    let LanguageLists {
        recent: top,
        official: rest,
        ..
    } = language_rows(&list, &[], &recent, "en", "portugues");
    assert!(top.is_empty());
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].info.id, "pt-br");

    let LanguageLists {
        recent: top,
        official: rest,
        ..
    } = language_rows(&list, &[], &recent, "en", "klingon");
    assert!(top.is_empty() && rest.is_empty());
}

#[test]
fn beta_packs_list_after_the_official_ones_unless_already_shown() {
    let list = [official("en", "English", "English")];
    let beta = |id: &str, name: &str, native: &str| LanguagePackInfoData {
        is_official: false,
        is_beta: true,
        ..official(id, name, native)
    };
    let betas = [
        beta("vi-raw", "Vietnamese", "Tiếng Việt (beta)"),
        beta("ja-raw", "Japanese", "日本語 (beta)"),
    ];
    // A beta pack used before shows once, in the recent section.
    let recent = [custom("ja-raw", "Japanese")];
    let lists = language_rows(&list, &betas, &recent, "en", "");
    let ids = |rows: &[super::LanguageRow]| -> Vec<String> {
        rows.iter().map(|r| r.info.id.clone()).collect()
    };
    assert_eq!(ids(&lists.recent), ["ja-raw"]);
    assert_eq!(ids(&lists.official), ["en"]);
    assert_eq!(ids(&lists.beta), ["vi-raw"]);

    // Search finds a beta pack by its native name, diacritics folded.
    let lists = language_rows(&list, &betas, &[], "en", "tieng viet");
    assert!(lists.official.is_empty());
    assert_eq!(ids(&lists.beta), ["vi-raw"]);
}

#[test]
fn beta_names_drop_the_suffix_telegram_adds() {
    assert_eq!(super::shown_name("Tiếng Việt (beta)"), "Tiếng Việt");
    assert_eq!(super::shown_name("Русский (raw)"), "Русский");
    assert_eq!(super::shown_name("Deutsch"), "Deutsch");
}

#[test]
fn kit_strings_follow_the_pack_where_the_kit_has_the_language() {
    for (pack, base, language, locale) in [
        ("en", "", "en", "en"),
        ("ar", "", "ar", "ar"),
        ("ar-sa", "", "ar-sa", "ar"),
        ("da", "", "da", "da"),
        ("es", "", "es", "es"),
        ("es-419", "", "es-419", "es"),
        ("fr", "", "fr", "fr"),
        ("fr-ca", "", "fr-ca", "fr"),
        ("it", "", "it", "it"),
        ("ko", "", "ko", "ko"),
        ("ko-kr", "", "ko-kr", "ko"),
        ("ru", "", "ru", "ru"),
        ("ru-raw", "", "ru", "ru"),
        ("uk", "", "uk", "uk"),
        ("my-custom-pack", "ru-raw", "ru", "ru"),
        ("pt-br", "", "pt-br", "pt-BR"),
        ("ja", "", "ja", "ja"),
        ("classic-zh-cn", "", "zh", "zh-CN"),
        ("zhcncc", "", "zh", "zh-CN"),
        ("zh-hant-raw", "", "zh", "zh-TW"),
        ("zh-hant-hk", "", "zh", "zh-HK"),
        ("zh-hk", "", "zh", "zh-HK"),
        ("zh-tw", "", "zh", "zh-TW"),
        ("zhtw", "", "zh", "zh-TW"),
        ("classic-zh-tw", "", "zh", "zh-TW"),
        ("zh-hans-raw", "", "zh", "zh-CN"),
        ("my-custom-pack", "", "zh", "zh-CN"),
        ("my-custom-pack", "", "zh-hant", "zh-TW"),
        // The kit follows the overlay layered from the base pack, so its
        // strings never come out Simplified next to Traditional ones.
        ("my-custom-pack", "zh-hant-raw", "zh", "zh-TW"),
        ("my-custom-pack", "zh-hans-raw", "zh", "zh-CN"),
        ("kozhanov", "", "ru", "ru"),
        ("zhuk", "", "en", "en"),
        ("he", "", "he", "en"),
    ] {
        let choice = LanguageChoice {
            pack_id: pack.into(),
            base_pack_id: base.into(),
            plural_code: language.into(),
            ..Default::default()
        };
        let snapshot = quill::lang::prefs::build_snapshot(&choice, &[], &[]);
        assert_eq!(super::kit_locale(&snapshot), locale, "{pack} on {base}");
    }
}
