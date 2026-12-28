//! Contact, chat, hashtag, spellcheck, language and translation preferences.
use super::*;

/// Slice A6: local-only contacts preferences, persisted as JSON next to
/// the account root (`contacts_prefs.json`). Client-side only —
/// TDLib 1.8.67 has no contact-sync switch (concept-level check of
/// `schema/td_api.tl`; TGX implements sync client-side in
/// `TdlibContactManager`):
/// - `sync_enabled`: when true (default), opening the Contacts tab
///   refreshes the list via `getContacts`; when false, the tab shows
///   the last loaded snapshot and never syncs.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactPrefs {
    #[serde(default = "default_true")]
    pub sync_enabled: bool,
}

impl Default for ContactPrefs {
    fn default() -> Self {
        Self { sync_enabled: true }
    }
}

fn contact_prefs_path(paths: &AccountPaths) -> PathBuf {
    paths.root.join("contacts_prefs.json")
}

/// Load contacts prefs; missing or corrupt files fall back to defaults
/// (never a hard error — prefs must not block startup).
pub fn load_contact_prefs(paths: &AccountPaths) -> ContactPrefs {
    std::fs::read(contact_prefs_path(paths))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Persist contacts prefs, waiting for the disk; the caller notes a failure.
pub fn save_contact_prefs(paths: &AccountPaths, prefs: &ContactPrefs) -> std::io::Result<()> {
    write_json_atomic(&contact_prefs_path(paths), prefs)
}

/// Display density for the Newsfeed pane, matching Telegram Desktop's
/// collapsed/expanded toggle (defaults to `Collapsed`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum NewsfeedViewMode {
    #[default]
    Collapsed,
    Expanded,
}

impl NewsfeedViewMode {
    /// Returns the opposite display mode.
    pub fn toggled(self) -> Self {
        match self {
            Self::Collapsed => Self::Expanded,
            Self::Expanded => Self::Collapsed,
        }
    }
}

/// Chat-composer behavior prefs, persisted as JSON next to the account
/// root (`chat_prefs.json`). Client-side only (no TDLib setting):
/// - `send_key_mode`: which keystroke sends a message
///   (`composer::SendKeyMode`; parity:settings-enter-send,
///   parity:settings-ctrlenter-send).
/// - `spellcheck_enabled`: flag misspelled words in the composer
///   (macOS: system NSSpellChecker; elsewhere an English wordlist).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatPrefs {
    #[serde(default)]
    pub send_key_mode: crate::composer::SendKeyMode,
    #[serde(default = "default_true")]
    pub spellcheck_enabled: bool,
    /// Telegram Desktop's "Suggest emoji replacements" (`suggestEmoji`,
    /// default on): `:name` in the composer offers matching emoji.
    #[serde(default = "default_true")]
    pub suggest_emoji: bool,
    /// Quill's own (default off): words in the composer that have an
    /// emoji get a soft highlight, and pointing at one offers its emoji
    /// (`emoji_words`). Only with `suggest_emoji` on. Stored under a new
    /// key: the old one was on by default and written by every save, so
    /// a stored `true` never meant the user chose it.
    #[serde(default, rename = "emoji_word_highlights")]
    pub highlight_emoji_words: bool,
    /// Words the user said not to highlight ("Don't Suggest Emoji for
    /// This Word"), normalized; managed in Settings › Chats.
    #[serde(default)]
    pub emoji_word_blocklist: Vec<String>,
    /// Telegram Desktop's "Replace emoji automatically" (`replaceEmoji`,
    /// default on): `:-)`, `<3` and `:name:` become emoji as you type.
    #[serde(default = "default_true")]
    pub replace_emoji: bool,
    /// Telegram Desktop's "System text replacements" (`systemTextReplace`,
    /// default on, macOS only): the user's Keyboard → Text Replacements
    /// apply as they type in the composer (`system_text_replace`).
    #[serde(default = "default_true")]
    pub system_text_replace: bool,
    /// tdesktop's `profile-media-tabs-expanded` experimental option
    /// (default off): the shared-media gallery shows Photos and Videos as
    /// two tabs instead of one Media tab. A local client option, not an
    /// account setting.
    #[serde(default)]
    pub profile_media_tabs_expanded: bool,
    /// How many times the Disable Sharing box was shown; tdesktop shows it
    /// three times, then the menu entry acts at once.
    #[serde(default)]
    pub disable_sharing_box_shown: u32,
    /// "Got it" on the rich paste notice for non-Premium users (tdesktop
    /// `rich_paste_toast_hidden`): it never shows again.
    #[serde(default)]
    pub rich_paste_toast_hidden: bool,
    /// Message widgets run (Quill's own, default off): a widget is code a
    /// bot sends, so it runs only once the user accepted the warning. A
    /// file written before the switch existed reads as off.
    #[serde(default)]
    pub message_widgets: crate::message_widget::Permission,
    /// The Add Story button beside the search field was hidden from its
    /// menu (tdesktop `dialogs-add-story-hidden`); the own story menu
    /// brings it back.
    #[serde(default)]
    pub add_story_button_hidden: bool,
    /// The "Add your birthday" chat-list suggestion was dismissed: keep it
    /// hidden locally even if Telegram's servers re-offer
    /// `suggestedActionSetBirthdate`.
    #[serde(default)]
    pub birthday_suggestion_hidden: bool,
    /// The Newsfeed tab shows above the chat list when Telegram offers it
    /// (Quill's own, default on): Settings › Appearance and the tab's own
    /// menu turn it off.
    #[serde(default = "default_true")]
    pub show_newsfeed: bool,
    /// The toast saying where a hidden Newsfeed comes back was shown (or
    /// the user hid it from Settings, where it comes back): it never shows
    /// again.
    #[serde(default)]
    pub newsfeed_hide_hint_shown: bool,
    /// Newsfeed layout density: compact scannable rows (`Collapsed`, default)
    /// or full post cards (`Expanded`).
    #[serde(default)]
    pub newsfeed_view_mode: NewsfeedViewMode,
    /// The send box's "HD" (tdesktop `sendLargePhotos`): the choice of the
    /// last send that offered it, for every later one.
    #[serde(default)]
    pub send_large_photos: bool,
}

impl Default for ChatPrefs {
    fn default() -> Self {
        Self {
            send_key_mode: crate::composer::SendKeyMode::default(),
            // Telegram Desktop ships spellcheck on; match that.
            spellcheck_enabled: true,
            suggest_emoji: true,
            highlight_emoji_words: false,
            emoji_word_blocklist: Vec::new(),
            replace_emoji: true,
            system_text_replace: true,
            profile_media_tabs_expanded: false,
            disable_sharing_box_shown: 0,
            rich_paste_toast_hidden: false,
            message_widgets: crate::message_widget::Permission::Off,
            add_story_button_hidden: false,
            birthday_suggestion_hidden: false,
            show_newsfeed: true,
            newsfeed_hide_hint_shown: false,
            newsfeed_view_mode: NewsfeedViewMode::default(),
            send_large_photos: false,
        }
    }
}

/// Load chat prefs; missing or corrupt files fall back to defaults
/// (never a hard error — prefs must not block startup).
pub fn load_chat_prefs(paths: &AccountPaths) -> ChatPrefs {
    load_json_prefs(paths, "chat_prefs.json")
}

/// Persist chat prefs; a failure reaches the status note through
/// [`take_deferred_write_failure`].
pub fn save_chat_prefs(paths: &AccountPaths, prefs: &ChatPrefs) {
    save_json_prefs(paths, "chat_prefs.json", prefs)
}

/// Load the hashtags the user has sent (`recent_hashtags.json`); missing
/// or corrupt files read as empty.
pub fn load_recent_hashtags(paths: &AccountPaths) -> crate::suggest::RecentHashtags {
    load_json_prefs(paths, "recent_hashtags.json")
}

/// Persist the recent hashtags.
pub fn save_recent_hashtags(paths: &AccountPaths, recent: &crate::suggest::RecentHashtags) {
    save_json_prefs(paths, "recent_hashtags.json", recent)
}

/// Slice parity:platform-spellcheck: the user's own words ("Add to
/// dictionary"), persisted as JSON next to the account root
/// (`spellcheck_words.json`). A plain sorted Vec on disk; the engine
/// holds them in a HashSet at runtime.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpellcheckWords {
    #[serde(default)]
    pub words: Vec<String>,
}

/// Load custom words; missing or corrupt files fall back to empty
/// (never a hard error — prefs must not block startup).
pub fn load_spellcheck_words(paths: &AccountPaths) -> SpellcheckWords {
    load_json_prefs(paths, "spellcheck_words.json")
}

/// Persist custom words.
pub fn save_spellcheck_words(paths: &AccountPaths, prefs: &SpellcheckWords) {
    save_json_prefs(paths, "spellcheck_words.json", prefs)
}

/// The spelling dictionaries the user picked (Linux: Hunspell codes such
/// as `en_US`; tdesktop's "Settings > Advanced > Spell checker" language
/// list), persisted as `spellcheck_languages.json`. Empty follows the
/// system locale.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpellcheckLanguages {
    #[serde(default)]
    pub languages: Vec<String>,
}

/// Load the picked spelling languages; missing or corrupt files read as
/// empty (automatic).
pub fn load_spellcheck_languages(paths: &AccountPaths) -> SpellcheckLanguages {
    load_json_prefs(paths, "spellcheck_languages.json")
}

/// Persist the picked spelling languages.
pub fn save_spellcheck_languages(paths: &AccountPaths, prefs: &SpellcheckLanguages) {
    save_json_prefs(paths, "spellcheck_languages.json", prefs)
}

/// Slice parity:settings-language: local-only app language preference,
/// persisted as JSON next to the account root (`language_prefs.json`).
/// `system_language_code` is the IETF tag sent in TDLib's
/// `setTdlibParameters` (hardcoded `"en"` before this slice). TDLib
/// parameters are sent once at startup, so a change takes effect on
/// restart — no runtime application is attempted:
/// `setOption("language_pack_id")` is real (schema 1.8.67 :15662) but it
/// only names a downloaded language-pack database whose strings the
/// client then fetches via `getLanguagePackString`/`updateLanguagePackStrings`
/// (schema 1.8.67 :10970); Quill's own strings are hardcoded English, so
/// the option would change nothing visible. Full UI-string translation is
/// a separate project and out of scope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LanguagePrefs {
    /// IETF language tag, e.g. "en", "es", "zh".
    #[serde(default = "default_language_code")]
    pub system_language_code: String,
}

/// Default app language tag.
pub const DEFAULT_LANGUAGE_CODE: &str = "en";

fn default_language_code() -> String {
    DEFAULT_LANGUAGE_CODE.to_string()
}

/// TDLib `setTdlibParameters` tags offered in Settings (code, native
/// name). Language tags only — Quill's UI strings stay English.
pub const SUPPORTED_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("ar", "العربية"),
    ("he", "עברית"),
    ("fa", "فارسی"),
    ("zh", "中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("tr", "Türkçe"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("id", "Bahasa Indonesia"),
];

impl Default for LanguagePrefs {
    fn default() -> Self {
        Self {
            system_language_code: default_language_code(),
        }
    }
}

/// Load language prefs; missing or corrupt files fall back to defaults
/// (never a hard error — prefs must not block startup). A stored tag
/// that isn't in `SUPPORTED_LANGUAGES` (hand-edited JSON, removed
/// entries) falls back to `DEFAULT_LANGUAGE_CODE`.
pub fn load_language_prefs(paths: &AccountPaths) -> LanguagePrefs {
    let prefs: LanguagePrefs = load_json_prefs(paths, "language_prefs.json");
    if SUPPORTED_LANGUAGES
        .iter()
        .any(|(code, _)| *code == prefs.system_language_code)
    {
        prefs
    } else {
        LanguagePrefs::default()
    }
}

/// Persist language prefs.
pub fn save_language_prefs(paths: &AccountPaths, prefs: &LanguagePrefs) {
    save_json_prefs(paths, "language_prefs.json", prefs)
}

/// parity:settings-session-details: tdesktop's "Rename current device"
/// (`customDeviceModel`). An empty string means "use the default". It is
/// the `device_model` of `setTdlibParameters`, so a change applies after
/// Quill restarts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DevicePrefs {
    #[serde(default)]
    pub custom_device_model: String,
}

/// tdesktop `kMaxDeviceModelLength`.
pub const MAX_DEVICE_MODEL_LEN: usize = 64;

/// Device model reported when no custom name is set.
pub const DEFAULT_DEVICE_MODEL: &str = "Desktop";

/// Collapse whitespace and cap the length (tdesktop `CleanAndSimplify`
/// plus the field's max length).
pub fn clean_device_model(raw: &str) -> String {
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_DEVICE_MODEL_LEN).collect()
}

/// The `device_model` to send: the cleaned custom name, else the default.
pub fn select_device_model(custom: &str) -> String {
    let cleaned = clean_device_model(custom);
    if cleaned.is_empty() {
        DEFAULT_DEVICE_MODEL.to_string()
    } else {
        cleaned
    }
}

/// Load the device prefs (`device_prefs.json`); missing or corrupt files
/// fall back to defaults.
pub fn load_device_prefs(paths: &AccountPaths) -> DevicePrefs {
    load_json_prefs(paths, "device_prefs.json")
}

/// Persist the device prefs.
pub fn save_device_prefs(paths: &AccountPaths, prefs: &DevicePrefs) {
    save_json_prefs(paths, "device_prefs.json", prefs)
}

/// Load the translation prefs (`translate_prefs.json`); missing or corrupt
/// files fall back to defaults.
pub fn load_translate_prefs(paths: &AccountPaths) -> crate::translate::TranslatePrefs {
    load_json_prefs(paths, "translate_prefs.json")
}

/// Persist the translation prefs.
pub fn save_translate_prefs(paths: &AccountPaths, prefs: &crate::translate::TranslatePrefs) {
    save_json_prefs(paths, "translate_prefs.json", prefs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Every install starts with widgets off, an older prefs file too:
    /// a file written before the switch existed has no key for it.
    #[test]
    fn message_widgets_start_off() {
        assert_eq!(
            ChatPrefs::default().message_widgets,
            crate::message_widget::Permission::Off
        );
        let old: ChatPrefs =
            serde_json::from_str(r#"{"send_key_mode":"Enter","spellcheck_enabled":true}"#)
                .expect("an older file reads");
        assert_eq!(old.message_widgets, crate::message_widget::Permission::Off);
        let on: ChatPrefs = serde_json::from_str(r#"{"message_widgets":"on"}"#).expect("reads");
        assert_eq!(on.message_widgets, crate::message_widget::Permission::On);
    }

    #[test]
    fn birthday_suggestion_hidden_defaults_off_and_roundtrips() {
        assert!(!ChatPrefs::default().birthday_suggestion_hidden);
        let old: ChatPrefs = serde_json::from_str("{}").expect("older file reads");
        assert!(!old.birthday_suggestion_hidden);
        let hidden: ChatPrefs =
            serde_json::from_str(r#"{"birthday_suggestion_hidden":true}"#).expect("reads");
        assert!(hidden.birthday_suggestion_hidden);
    }

    /// A file from before Newsfeed existed shows it and still owes the hint.
    #[test]
    fn newsfeed_prefs_default_on_and_roundtrip() {
        let fresh = ChatPrefs::default();
        assert!(fresh.show_newsfeed);
        assert!(!fresh.newsfeed_hide_hint_shown);
        let old: ChatPrefs =
            serde_json::from_str(r#"{"send_key_mode":"Enter"}"#).expect("older file reads");
        assert!(old.show_newsfeed);
        assert!(!old.newsfeed_hide_hint_shown);
        let hidden = ChatPrefs {
            show_newsfeed: false,
            newsfeed_hide_hint_shown: true,
            newsfeed_view_mode: NewsfeedViewMode::Expanded,
            ..ChatPrefs::default()
        };
        let json = serde_json::to_string(&hidden).expect("writes");
        let back: ChatPrefs = serde_json::from_str(&json).expect("reads");
        assert!(!back.show_newsfeed);
        assert!(back.newsfeed_hide_hint_shown);
        assert_eq!(back.newsfeed_view_mode, NewsfeedViewMode::Expanded);
    }

    #[test]
    fn newsfeed_view_mode_defaults_collapsed_and_roundtrips() {
        assert_eq!(
            ChatPrefs::default().newsfeed_view_mode,
            NewsfeedViewMode::Collapsed
        );
        assert_eq!(
            NewsfeedViewMode::Collapsed.toggled(),
            NewsfeedViewMode::Expanded
        );
        assert_eq!(
            NewsfeedViewMode::Expanded.toggled(),
            NewsfeedViewMode::Collapsed
        );
        // Backwards-compatible load when the key is absent.
        let legacy: ChatPrefs =
            serde_json::from_str(r#"{"send_key_mode":"Enter","show_newsfeed":true}"#)
                .expect("older file reads");
        assert_eq!(legacy.newsfeed_view_mode, NewsfeedViewMode::Collapsed);
        // Persisted JSON round-trip on disk via save_chat_prefs / load_chat_prefs.
        let dir = std::env::temp_dir().join(format!(
            "quill-newsfeed-view-mode-prefs-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
        let expanded = ChatPrefs {
            newsfeed_view_mode: NewsfeedViewMode::Expanded,
            ..ChatPrefs::default()
        };
        save_chat_prefs(&paths, &expanded);
        assert_eq!(
            load_chat_prefs(&paths).newsfeed_view_mode,
            NewsfeedViewMode::Expanded
        );
        crate::settings::flush_deferred_writes();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn contact_prefs_roundtrip_and_missing_file() {
        // Slice A6: what the sync toggle is ultimately validating — the
        // stored value survives a load, and it defaults to ON.
        let dir =
            std::env::temp_dir().join(format!("quill-contact-prefs-test-{}", std::process::id()));
        let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
        assert_eq!(load_contact_prefs(&paths), ContactPrefs::default());
        assert!(ContactPrefs::default().sync_enabled);
        let prefs = ContactPrefs {
            sync_enabled: false,
        };
        save_contact_prefs(&paths, &prefs).expect("save works");
        assert_eq!(load_contact_prefs(&paths), prefs);
        std::fs::write(
            dir.join("accounts/primary/contacts_prefs.json"),
            b"not json",
        )
        .unwrap();
        assert_eq!(load_contact_prefs(&paths), ContactPrefs::default());
        // A contacts_prefs.json written before the field existed (empty
        // object) still loads with sync on.
        std::fs::write(dir.join("accounts/primary/contacts_prefs.json"), b"{}").unwrap();
        assert!(load_contact_prefs(&paths).sync_enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Slice parity:settings-language: the stored language tag survives
    /// a save/load roundtrip; a missing file defaults to "en"; an
    /// unsupported tag (hand-edited JSON) falls back to "en" rather
    /// than being reported to TDLib.
    #[test]
    fn language_prefs_roundtrip_default_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("quill-language-prefs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
        // Missing file → "en".
        assert_eq!(load_language_prefs(&paths), LanguagePrefs::default());
        assert_eq!(LanguagePrefs::default().system_language_code, "en");
        // Roundtrip.
        let prefs = LanguagePrefs {
            system_language_code: "de".to_string(),
        };
        save_language_prefs(&paths, &prefs);
        assert_eq!(load_language_prefs(&paths), prefs);
        crate::settings::flush_deferred_writes();
        // Unsupported tag → default, never an error.
        fs::write(
            paths.root.join("language_prefs.json"),
            br#"{"system_language_code": "xx"}"#,
        )
        .unwrap();
        assert_eq!(load_language_prefs(&paths), LanguagePrefs::default());
        // A file from before the field existed (empty object) still loads.
        fs::write(paths.root.join("language_prefs.json"), b"{}").unwrap();
        assert_eq!(load_language_prefs(&paths), LanguagePrefs::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn device_prefs_roundtrip_and_model_selection() {
        let dir = std::env::temp_dir().join(format!("quill-device-prefs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
        assert_eq!(load_device_prefs(&paths), DevicePrefs::default());
        let prefs = DevicePrefs {
            custom_device_model: "Work laptop".into(),
        };
        save_device_prefs(&paths, &prefs);
        assert_eq!(load_device_prefs(&paths), prefs);
        crate::settings::flush_deferred_writes();
        fs::write(paths.root.join("device_prefs.json"), b"not json").unwrap();
        assert_eq!(load_device_prefs(&paths), DevicePrefs::default());
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(select_device_model(""), "Desktop");
        assert_eq!(select_device_model("   "), "Desktop");
        assert_eq!(select_device_model("  My   Mac "), "My Mac");
        let long = "x".repeat(200);
        assert_eq!(
            select_device_model(&long).chars().count(),
            MAX_DEVICE_MODEL_LEN
        );
    }
}
