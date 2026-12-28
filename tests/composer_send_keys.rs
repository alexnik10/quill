//! Slice `parity:settings-enter-send` + `parity:settings-ctrlenter-send`:
//! the send-key mode policy. Proves through the public
//! `composer::should_send_on_enter` interface:
//! 1. `SendKeyMode::Enter` (default): plain Enter sends; Shift+Enter and
//!    Ctrl/Cmd+Enter do not; IME composition never sends.
//! 2. `SendKeyMode::CtrlEnter`: plain Enter does NOT send (inserts a
//!    newline); Ctrl/Cmd+Enter sends; Shift+Ctrl+Enter does not; IME
//!    composition never sends.
//! 3. `ChatPrefs` defaults to `SendKeyMode::Enter` and round-trips
//!    through JSON (missing file → defaults, never an error).

use quill::composer::{EnterEvent, SendKeyMode, should_send_on_enter};
use quill::ids::AccountKey;
use quill::settings::{AccountPaths, ChatPrefs, load_chat_prefs, save_chat_prefs};

fn ev(composing: bool, shift: bool, secondary: bool) -> EnterEvent {
    EnterEvent {
        composing,
        shift,
        secondary,
    }
}

#[test]
fn enter_mode_modifiers_do_not_send() {
    // Shift+Enter inserts a newline.
    assert!(!should_send_on_enter(
        ev(false, true, false),
        SendKeyMode::Enter
    ));
    // Ctrl/Cmd+Enter inserts a newline in Enter mode.
    assert!(!should_send_on_enter(
        ev(false, false, true),
        SendKeyMode::Enter
    ));
    assert!(!should_send_on_enter(
        ev(false, true, true),
        SendKeyMode::Enter
    ));
}

#[test]
fn enter_mode_ime_never_sends() {
    assert!(!should_send_on_enter(
        ev(true, false, false),
        SendKeyMode::Enter
    ));
    assert!(!should_send_on_enter(
        ev(true, false, true),
        SendKeyMode::Enter
    ));
}

#[test]
fn ctrl_enter_mode_plain_enter_does_not_send() {
    assert!(!should_send_on_enter(
        ev(false, false, false),
        SendKeyMode::CtrlEnter
    ));
    assert!(!should_send_on_enter(
        ev(false, true, false),
        SendKeyMode::CtrlEnter
    ));
}

#[test]
fn ctrl_enter_mode_secondary_sends() {
    assert!(should_send_on_enter(
        ev(false, false, true),
        SendKeyMode::CtrlEnter
    ));
    // Shift+Ctrl+Enter does not send.
    assert!(!should_send_on_enter(
        ev(false, true, true),
        SendKeyMode::CtrlEnter
    ));
}

#[test]
fn ctrl_enter_mode_ime_never_sends() {
    assert!(!should_send_on_enter(
        ev(true, false, true),
        SendKeyMode::CtrlEnter
    ));
    assert!(!should_send_on_enter(
        ev(true, false, false),
        SendKeyMode::CtrlEnter
    ));
}

#[test]
fn send_key_mode_default_is_enter() {
    assert_eq!(SendKeyMode::default(), SendKeyMode::Enter);
    assert_eq!(ChatPrefs::default().send_key_mode, SendKeyMode::Enter);
}

#[test]
fn chat_prefs_roundtrip_and_missing_file() {
    let dir = std::env::temp_dir().join(format!("quill-test-sendkeys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = AccountPaths::for_root(&dir, &AccountKey::primary());

    // Missing file → defaults, never an error.
    assert_eq!(load_chat_prefs(&paths).send_key_mode, SendKeyMode::Enter);

    let prefs = ChatPrefs {
        send_key_mode: SendKeyMode::CtrlEnter,
        spellcheck_enabled: false,
        suggest_emoji: false,
        replace_emoji: false,
        system_text_replace: false,
        profile_media_tabs_expanded: true,
        disable_sharing_box_shown: 2,
        rich_paste_toast_hidden: true,
        highlight_emoji_words: true,
        emoji_word_blocklist: vec!["ok".into()],
        message_widgets: quill::message_widget::Permission::On,
        add_story_button_hidden: true,
        birthday_suggestion_hidden: true,
        show_newsfeed: false,
        newsfeed_hide_hint_shown: true,
        newsfeed_view_mode: quill::settings::NewsfeedViewMode::Expanded,
        send_large_photos: true,
    };
    save_chat_prefs(&paths, &prefs);
    assert_eq!(load_chat_prefs(&paths), prefs);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn emoji_word_highlights_start_off_and_a_later_choice_sticks() {
    assert!(!ChatPrefs::default().highlight_emoji_words);

    let dir = std::env::temp_dir().join(format!(
        "quill-emoji-highlight-prefs-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
    std::fs::create_dir_all(&paths.root).unwrap();

    // A file from when it was on by default: every save wrote `true`.
    std::fs::write(
        paths.root.join("chat_prefs.json"),
        r#"{"highlight_emoji_words":true,"suggest_emoji":false}"#,
    )
    .unwrap();
    let mut prefs = load_chat_prefs(&paths);
    assert!(!prefs.highlight_emoji_words);
    assert!(!prefs.suggest_emoji, "the other prefs stay as saved");

    prefs.highlight_emoji_words = true;
    save_chat_prefs(&paths, &prefs);
    assert!(load_chat_prefs(&paths).highlight_emoji_words);

    let _ = std::fs::remove_dir_all(&dir);
}
