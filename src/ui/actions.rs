//! app action definitions (keybindings).
#![deny(clippy::indexing_slicing)]

use gpui_kit::*;

actions!(
    quill_ui,
    [
        FocusSidebar,
        FocusComposer,
        /// F6 / Shift+F6: cycle focus across visible top-level panes.
        FocusNextPane,
        FocusPrevPane,
        /// Open the next / previous chat in the visible list.
        NextChat,
        PrevChat,
        LoadOlder,
        OpenSearch,
        OpenChatSearch,
        ChatSearchNewer,
        ChatSearchOlder,
        CancelSearch,
        QuitApp,
        OpenSettings,
        /// Lock the app behind the local passcode.
        LockApp,
        /// kit Phase 7: close the window (Cmd/Ctrl+W, File menu). Quits on
        /// Linux/Windows; on macOS the app stays alive for its menu bar.
        CloseWindow,
        /// kit Phase 7: minimize the window (Cmd/Ctrl+M, Window menu).
        MinimizeWindow,
        /// kit Phase 7: zoom (maximize/restore) the window (Window menu).
        ZoomWindow,
        /// macOS app menu: Hide Quill (Cmd+H), Hide Others (Cmd+Opt+H) and
        /// Show All, the standard AppKit commands.
        HideApp,
        HideOtherApps,
        ShowAllApps,
        /// kit Phase 7: toggle fullscreen (F11 / Cmd+Ctrl+F, View menu).
        ToggleFullscreen,
        /// kit Phase 8: flip the whole app between light and dark
        /// (`chat_theme::set_theme_mode` drives the kit theme and the
        /// Quill token palette together; View menu).
        ToggleTheme,
        /// kit Phase 7: open the Quill repo in the browser (Help menu).
        OpenHelp,
        /// Slice parity:platform-shortcuts-reference: open the keyboard
        /// shortcuts reference dialog (Help menu).
        OpenShortcuts,
        SubmitPhone,
        SubmitCode,
        SubmitPassword,
        /// Composer formatting shortcuts, after tdesktop's InputField:
        /// Cmd/Ctrl+B / I / U and +Shift+X (strikethrough) / M (monospace) /
        /// . (quote) / P (spoiler) / N (clear formatting).
        FormatBold,
        FormatItalic,
        FormatUnderline,
        FormatStrikethrough,
        FormatMonospace,
        FormatBlockQuote,
        FormatSpoiler,
        FormatClear,
        /// Cmd/Ctrl+K inside the composer (key context `QuillComposer`):
        /// edit the link of the selection, or quick switch without one.
        ComposerEditLink,
        /// Cmd/Ctrl+Shift+D inside the composer: Formatting > Date.
        ComposerEditDate,
        /// Cmd/Ctrl+Shift+V: paste the clipboard text as plain text.
        ComposerPastePlain,
        /// "Code Language…" in the composer's Formatting menu: set the
        /// language of the fenced code block under the caret.
        ComposerEditCodeLanguage,
        /// Parity slice 5: step the fullscreen media viewer to the
        /// previous / next item (left/right arrows, viewer-open only).
        ViewerPrev,
        ViewerNext,
        /// Parity slice 5: reset the viewer visual's zoom/pan to fit (`0`).
        ViewerZoomReset,
        /// Parity slice 5: zoom the viewer visual in/out (`=` / `-`,
        /// viewer-open only).
        ViewerZoomIn,
        ViewerZoomOut,
        /// Viewer-open only: flip the photo horizontally (`h`) / vertically
        /// (`v`), copy it as an image (cmd-c), save it (cmd-s).
        ViewerFlipHorizontal,
        ViewerFlipVertical,
        ViewerCopy,
        ViewerSave,
        /// Quick Look (`space` on a local non-video file card in the media
        /// viewer, and the dismiss keystroke handed to `Window::preview_file`).
        ViewerQuickLook,
        /// B14: Space pauses / resumes the open story (story viewer only).
        StoryTogglePause,
        /// Shortcut pack (tdesktop `replyToPreviousMessage` /
        /// `replyToNextMessage`): Cmd/Ctrl+Up / Down.
        ReplyToPrevious,
        ReplyToNext,
        /// Cmd/Ctrl+O: the attach file picker.
        AttachFile,
        /// PageUp / PageDown / Home / End scroll the message history.
        HistoryPageUp,
        HistoryPageDown,
        HistoryToTop,
        HistoryToBottom,
        /// Delete / Backspace while messages are selected: the delete box.
        DeleteSelection,
        /// Cmd/Ctrl+Shift+A or Ctrl+Space toggles the focused message in
        /// the selection; Up / Down move the focus while selecting, Shift
        /// extends the range (tdesktop `HistoryInner::keyPressEvent`).
        ToggleMessageSelection,
        SelectionFocusOlder,
        SelectionFocusNewer,
        SelectionExtendOlder,
        SelectionExtendNewer,
        /// Cmd/Ctrl+0 (Saved Messages), +9 (Archive), +J (Contacts).
        OpenSavedMessages,
        OpenArchive,
        OpenContacts,
        /// Cmd/Ctrl+Alt+Home / End: first / last chat of the list.
        FirstChat,
        LastChat,
        /// Ctrl+Shift+Up / Down: previous / next chat folder.
        PrevFolder,
        NextFolder,
        /// Cmd/Ctrl+R: mark the open chat as read.
        MarkChatRead,
        /// Cmd/Ctrl+\: the open chat's context menu.
        ShowChatMenu,
        /// Cmd/Ctrl+]: the open chat's peek preview.
        ShowChatPreview,
        /// Commands of tdesktop's shortcut list (`core/shortcuts.cpp`) that
        /// have no default chord, set in Settings: send now, send without
        /// sound, pick a time and send, the scheduled messages, the link
        /// preview toggle, a round video message, archiving the chat and
        /// the recent actions of a channel.
        JustSend,
        SendSilently,
        ScheduleSend,
        ShowScheduledMessages,
        ToggleLinkPreview,
        RecordRoundMessage,
        AiComposeApply,
        ArchiveOpenChat,
        ShowAdminLog,
        /// Cmd/Ctrl+Shift+T: bring back the chat window closed last.
        ReopenClosedWindow,
        /// Hide or show the chat list column (`sidebar_reveal`): Cmd+Ctrl+S
        /// on macOS, Ctrl+Shift+S elsewhere, and the View menu.
        ToggleSidebar
    ]
);

/// Cmd/Ctrl+1..8: open the Nth pinned chat (`index` is zero-based).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct OpenPinnedChat {
    pub index: usize,
}

/// Switch to the Nth account of the Accounts list (tdesktop
/// `Command::ShowAccount1..6`; `index` is zero-based).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct ShowAccount {
    pub index: usize,
}

/// codex:spellcheck-native: composer context-menu "spelling" items. They
/// carry their word, so they are built per menu and dispatched by the
/// native menu (`NativeMenu` items are actions); never bound to keys.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct SpellingReplace {
    /// Byte range of `word` in the draft when the menu opened.
    pub start: usize,
    pub end: usize,
    pub word: String,
    pub replacement: String,
}

/// "Insert Unicode control character": one of Qt's control characters
/// (`composer_unicode`), built per menu; never bound to keys.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct ComposerInsertControlChar {
    pub character: char,
}

/// "Add to Dictionary".
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct SpellingLearn {
    pub word: String,
}

/// "Remove from Dictionary" (a word the user added earlier).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct SpellingUnlearn {
    pub word: String,
}

/// "Ignore" — accepted until quit.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct SpellingIgnore {
    pub word: String,
}

/// The composer's right-click "Suggest Emoji" for the word at the click
/// (`emoji_words_menu`), built per menu; never bound to keys.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct EmojiWordSuggest {
    /// Byte range of `word` in the draft when the menu opened.
    pub start: usize,
    pub end: usize,
    pub word: String,
}

/// "Don't Suggest Emoji for This Word": the word (normalized) joins the
/// list in Settings › Chats.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct EmojiWordBlock {
    pub word: String,
}

/// "Turn Off Emoji Suggestions": words are no longer highlighted.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = quill_ui, no_json)]
pub struct EmojiWordsOff;
