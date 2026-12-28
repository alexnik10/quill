//! Composer spellcheck UI (codex:spellcheck-native), after Telegram
//! Desktop's `Spellchecker::SpellingHighlighter`:
//!
//! - misspelled words get a red wavy underline, a text decoration of the
//!   kit Textarea (Kit 0.10), drawn in the text's own layout;
//! - every edit shifts the existing underlines with the text, then
//!   schedules a background re-check — after a "cold" pause while a word
//!   is being typed, almost immediately after a space, punctuation or a
//!   deletion. The checker caches per-word answers, so a re-check of a
//!   long draft only asks the dictionary about new words;
//! - right-click on a misspelled word: suggestions first (click replaces
//!   the word, undoably), then "Add to Dictionary" and "Ignore"; on a word
//!   the user added, "Remove from Dictionary". Cut / Copy / Paste /
//!   Select All follow.
#![deny(clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::Duration;

use super::actions::{SpellingIgnore, SpellingLearn, SpellingReplace, SpellingUnlearn};
use super::app::QuillApp;
use super::chat_theme::danger;
use super::spell_state::{Check, EngineBuild};
use gpui_kit::component::input::{Copy, Cut, Paste, SelectAll, TextDecoration};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::spell_dict::EngineKind;
use quill::spellcheck::{
    LearnedIn, MAX_SUGGESTIONS, SpellChecker, is_typing_word, shift_misspellings, word_at,
};

/// Re-check delay while a word is being typed (tdesktop
/// `kColdSpellcheckingTimeout` is 1s; a little snappier here).
const COLD_DELAY: Duration = Duration::from_millis(700);
/// Re-check delay after a separator, deletion or paste: just enough to
/// coalesce a burst of edits.
const WARM_DELAY: Duration = Duration::from_millis(40);

/// What the engine behind the composer's underlines is, for the
/// Appearance → Spelling row.
pub(super) struct SpellInfo {
    pub kind: EngineKind,
    /// Dictionaries the user can pick (empty where the OS owns the list).
    pub available: Vec<String>,
    /// Dictionaries in use.
    pub active: Vec<String>,
    /// The user's explicit picks (empty: automatic).
    pub chosen: Vec<String>,
}

impl SpellInfo {
    /// The hint under the "Check spelling" switch.
    pub(super) fn hint(&self) -> String {
        let engine = match self.kind {
            EngineKind::System if cfg!(target_os = "macos") => {
                tr(keys::Q_MISC_USING_THE_MACOS_SPELLING_LANGUAGES)
            }
            EngineKind::System => tr(keys::Q_MISC_USING_THE_WINDOWS_SPELLING_LANGUAGES),
            EngineKind::Hunspell => tr(keys::Q_MISC_USING_HUNSPELL_DICTIONARIES),
            EngineKind::None if cfg!(windows) => {
                return tr(keys::Q_MISC_WINDOWS_SPELL_CHECKING_ISNT_AVAILABLE).to_string();
            }
            EngineKind::None => {
                return tr(keys::Q_MISC_NO_SPELLING_DICTIONARIES_FOUND_INSTALL).to_string();
            }
        };
        tr_with(
            keys::Q_MISC_UNDERLINE_MISSPELLED_WORDS_IN_THE,
            &[("engine", engine)],
        )
    }
}

impl QuillApp {
    /// Where Hunspell dictionaries are searched: the ones downloaded in
    /// Appearance → Spelling first, then the system folders.
    #[cfg(not(target_os = "macos"))]
    fn spell_dictionary_dirs() -> Vec<std::path::PathBuf> {
        quill::spell_catalog::with_managed_dir(
            quill::settings::safe_app_root().as_deref(),
            quill::spell_dict::standard_dictionary_dirs_from_env(),
        )
    }

    /// The platform engine and what it reports: macOS NSSpellChecker,
    /// Windows ISpellChecker, else Hunspell dictionaries from disk
    /// (`quill::spell_dict`); with none of those, checking is off.
    /// `chosen` is the user's explicit language list.
    pub(super) fn build_spell_engine(chosen: &[String]) -> (Arc<SpellChecker>, SpellInfo) {
        #[cfg(target_os = "macos")]
        {
            let checker = match super::spellcheck_mac::SystemSpellBackend::new() {
                Some(backend) => SpellChecker::new(Arc::new(backend)),
                None => SpellChecker::wordlist(),
            };
            let info = SpellInfo {
                kind: EngineKind::System,
                available: Vec::new(),
                active: Vec::new(),
                chosen: Vec::new(),
            };
            let _ = chosen;
            (Arc::new(checker), info)
        }
        #[cfg(windows)]
        {
            let locales = quill::spell_win::user_locale_tags();
            let system = quill::spell_win::WindowsSpellBackend::new(&locales, chosen);
            let mut engine = quill::spell_dict::hunspell_engine(
                &Self::spell_dictionary_dirs(),
                &locales,
                chosen,
            );
            if let Some(system) = system {
                engine.available = system.available_languages();
                engine.active = system.active_languages();
                engine.kind = EngineKind::System;
                engine.checker = Arc::new(SpellChecker::new(Arc::new(system)));
            }
            let info = SpellInfo {
                kind: engine.kind,
                available: engine.available,
                active: engine.active,
                chosen: chosen.to_vec(),
            };
            (engine.checker, info)
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let engine = quill::spell_dict::hunspell_engine(
                &Self::spell_dictionary_dirs(),
                &quill::spell_dict::system_locales(),
                chosen,
            );
            let info = SpellInfo {
                kind: engine.kind,
                available: engine.available,
                active: engine.active,
                chosen: chosen.to_vec(),
            };
            (engine.checker, info)
        }
    }

    /// The engine at startup, built synchronously. `app_words` loads the
    /// words added on platforms without a system dictionary, and the
    /// language picks. Only demo fixtures use this; the live app starts
    /// with [`Self::provisional_spellchecker`] and builds the real engine
    /// off the UI thread.
    pub(super) fn new_spellchecker(app_words: bool) -> (Arc<SpellChecker>, SpellInfo) {
        let paths = Self::appearance_paths();
        let chosen = if app_words {
            quill::settings::load_spellcheck_languages(&paths).languages
        } else {
            Vec::new()
        };
        let (checker, info) = Self::build_spell_engine(&chosen);
        if app_words {
            checker.set_app_words(quill::settings::load_spellcheck_words(&paths).words);
        }
        (checker, info)
    }

    /// The checker used until the platform engine is ready: the embedded
    /// wordlist plus the persisted app words, no OS or disk dictionary
    /// calls. Returns the user's language picks for the engine build.
    pub(super) fn provisional_spellchecker() -> (Arc<SpellChecker>, SpellInfo, Vec<String>) {
        let paths = Self::appearance_paths();
        let chosen = quill::settings::load_spellcheck_languages(&paths).languages;
        let checker = Arc::new(SpellChecker::wordlist());
        checker.set_app_words(quill::settings::load_spellcheck_words(&paths).words);
        let info = SpellInfo {
            kind: if cfg!(any(target_os = "macos", windows)) {
                EngineKind::System
            } else {
                EngineKind::Hunspell
            },
            available: Vec::new(),
            active: Vec::new(),
            chosen: chosen.clone(),
        };
        (checker, info, chosen)
    }

    /// Build the platform engine on a background task and swap it in when
    /// it resolves (the old checker keeps answering meanwhile). A newer
    /// call replaces a pending one.
    pub(super) fn start_spell_engine(&mut self, chosen: Vec<String>, cx: &mut Context<Self>) {
        let build = self.spell.engine_builder.clone();
        // screen-scope: the spell engine belongs to the app, not to an
        // account; it installs on whichever screen is up when it is built
        let task = Self::spawn_app(cx, async move |this, cx| {
            let (checker, info) = cx.background_spawn(async move { build(&chosen) }).await;
            let _ = this.update(cx, |this, cx| this.install_spell_engine(checker, info, cx));
        });
        self.spell.engine_build = EngineBuild::Building { _task: task };
    }

    fn install_spell_engine(
        &mut self,
        checker: Arc<SpellChecker>,
        info: SpellInfo,
        cx: &mut Context<Self>,
    ) {
        self.spell.engine_build = EngineBuild::Idle;
        // Words learned while the engine was loading carry over.
        checker.set_app_words(self.spell.checker.app_words());
        self.spell.checker = checker;
        self.spell.info = info;
        // Every window's composer is checked again with the new engine.
        self.in_every_window(cx, |this, cx| {
            if !this.chat_prefs.spellcheck_enabled {
                // Off: nothing is seeded or checked, so turning it on later
                // finds an unchecked draft and checks it.
                let text = this.composer.read(cx).value().to_string();
                this.sync_spellcheck(&text, cx);
                return;
            }
            this.composer_ui.spelling.underlines.found.clear();
            this.composer_ui.spelling.underlines.text = this.composer.read(cx).value().to_string();
            this.notify_composer(cx);
            this.schedule_spellcheck(WARM_DELAY, cx);
        });
        cx.notify();
    }

    /// The user picked other spelling languages (empty: automatic):
    /// persist, rebuild the engine in the background and re-check the
    /// draft once it is in.
    pub(super) fn set_spell_languages(&mut self, chosen: Vec<String>, cx: &mut Context<Self>) {
        let prefs = quill::settings::SpellcheckLanguages {
            languages: chosen.clone(),
        };
        quill::settings::save_spellcheck_languages(&Self::appearance_paths(), &prefs);
        self.spell.info.chosen = chosen.clone();
        self.start_spell_engine(chosen, cx);
        cx.notify();
    }

    /// Per input event: carry the underlines across the edit and schedule
    /// the debounced background re-check. Cheap — no dictionary calls.
    pub(super) fn sync_spellcheck(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.chat_prefs.spellcheck_enabled {
            self.composer_ui.spelling.check = Check::Idle;
            self.composer_ui.spelling.underlines.text.clear();
            if !self.composer_ui.spelling.underlines.found.is_empty() {
                self.composer_ui.spelling.underlines.found.clear();
                cx.notify();
            }
            return;
        }
        if text == self.composer_ui.spelling.underlines.text && !text.is_empty() {
            return;
        }
        let shifted = shift_misspellings(
            &self.composer_ui.spelling.underlines.text,
            text,
            &self.composer_ui.spelling.underlines.found,
        );
        let delay = if !self.composer_ui.spelling.underlines.text.is_empty()
            && is_typing_word(&self.composer_ui.spelling.underlines.text, text)
        {
            COLD_DELAY
        } else {
            WARM_DELAY
        };
        if shifted != self.composer_ui.spelling.underlines.found {
            self.composer_ui.spelling.underlines.found = shifted;
            // The underlines are drawn in the composer.
            self.notify_composer(cx);
        }
        self.composer_ui.spelling.underlines.text = text.to_string();
        self.schedule_spellcheck(delay, cx);
    }

    /// Re-check `spell_checked_text` on a background thread after
    /// `delay`; replaces (cancels) any pending check. The result is
    /// dropped if the draft changed meanwhile — that edit scheduled its own.
    fn schedule_spellcheck(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let text = self.composer_ui.spelling.underlines.text.clone();
        if text.trim().is_empty() {
            self.composer_ui.spelling.check = Check::Idle;
            return;
        }
        let checker = self.spell.checker.clone();
        // The result lands in the window whose composer was checked and
        // redraws that composer (`notify_composer`, its slices in place).
        self.composer_ui.spelling.check = Check::Checking {
            _task: self.spawn_scoped(cx, async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let checked = text.clone();
                let found = cx
                    .background_spawn(async move { checker.check_text(&checked) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    // Answered: a replaced check was dropped, so this one is
                    // the one in flight.
                    this.composer_ui.spelling.check = Check::Idle;
                    if this.chat_prefs.spellcheck_enabled
                        && this.composer_ui.spelling.underlines.text == text
                        && this.composer_ui.spelling.underlines.found != found
                    {
                        this.composer_ui.spelling.underlines.found = found;
                        // The underlines are drawn in the composer.
                        this.notify_composer(cx);
                    }
                });
            }),
        };
    }

    /// Check the current draft synchronously (screenshot fixtures, so the
    /// first captured frame already has its underlines).
    pub(super) fn spellcheck_now(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().to_string();
        self.composer_ui.spelling.check = Check::Idle;
        self.composer_ui.spelling.underlines.found = if self.chat_prefs.spellcheck_enabled {
            self.spell.checker.check_text(&text)
        } else {
            Vec::new()
        };
        self.composer_ui.spelling.underlines.text = text;
        cx.notify();
    }

    /// The Check spelling switch changed: every window's composer drops its
    /// underlines (off) or is checked for the draft it already holds (on).
    pub(super) fn sync_spellcheck_everywhere(&mut self, cx: &mut Context<Self>) {
        self.in_every_window(cx, |this, cx| {
            let text = this.composer.read(cx).value().to_string();
            this.sync_spellcheck(&text, cx);
        });
        cx.notify();
    }

    /// After the dictionary changed: re-check every window's composer
    /// soon. `accepted` is the word the user just added or ignored: it
    /// loses its underline at once, by its text, so the UI thread never
    /// waits on the spell backend; the background check settles the rest.
    fn recheck_spelling(&mut self, accepted: Option<&str>, cx: &mut Context<Self>) {
        self.in_every_window(cx, |this, cx| {
            let text = this.composer.read(cx).value().to_string();
            if !this.chat_prefs.spellcheck_enabled {
                this.sync_spellcheck(&text, cx);
                return;
            }
            this.composer_ui.spelling.underlines.text = text;
            if let Some(word) = accepted {
                this.composer_ui
                    .spelling
                    .underlines
                    .found
                    .retain(|m| m.word != word);
            }
            this.notify_composer(cx);
            this.schedule_spellcheck(WARM_DELAY, cx);
        });
        cx.notify();
    }

    /// The composer's right-click menu (replaces the kit default, so the
    /// edit items are rebuilt here). Use as the Textarea's
    /// `context_menu` builder: see [`deferred_input_menu`] for why it
    /// returns an empty menu and shows the real one a moment later.
    pub(super) fn composer_context_menu(
        owner: WeakEntity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> NativeMenu {
        // The window the click is in, noted now: the menu is built a
        // moment later, outside any window's scope, and would read the
        // main window's composer, text and spelling instead.
        let scope = owner
            .upgrade()
            .and_then(|app| app.read(cx).window_scope_of(window));
        deferred_input_menu(window, cx, move |cx| {
            let Some(app) = owner.upgrade() else {
                return edit_menu_items(NativeMenu::new(), false, false);
            };
            app.update(cx, |this, cx| {
                this.in_window_scope(scope, cx, |this, cx| Self::build_composer_menu(this, cx))
            })
            .unwrap_or_else(|| edit_menu_items(NativeMenu::new(), false, false))
        })
    }

    /// The menu itself; reads the composer, so only call it outside the
    /// composer's own update (see [`deferred_input_menu`]), in the scope of
    /// the window it is for.
    fn build_composer_menu(app: &Self, cx: &App) -> NativeMenu {
        let menu = NativeMenu::new();
        let input = app.composer.read(cx);
        let selection = input.selected_range();
        let caret = selection.start;
        let has_selection = !selection.is_empty();
        let mut menu = menu;
        if app.chat_prefs.spellcheck_enabled {
            let text = input.value().to_string();
            menu = spelling_menu_items(menu, &app.spell.checker, &text, selection.clone());
        }
        let menu = app.emoji_word_menu_items(menu, &input.value(), selection);
        // Cut / Copy / Paste / Paste as Plain Text / Select All, then the
        // Formatting submenu with its shortcuts (tdesktop's field menu).
        let menu = Self::unicode_control_menu(edit_menu_items(menu, has_selection, true));
        let in_code_block = if app.chat_ui.rich.editor_open() {
            quill::code_language::fence_at(&input.value(), caret).is_some()
        } else {
            app.composer_code_block_at_caret(cx).is_some()
        };
        let date_enabled = app.composer_date_enabled(cx);
        let without_button = !app.shape().format_button();
        Self::formatting_menu_items(
            menu.separator(),
            has_selection,
            in_code_block,
            date_enabled,
            without_button,
        )
    }

    pub(super) fn on_spelling_replace(
        &mut self,
        action: &SpellingReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.composer.read(cx).value().to_string();
        // The draft may have changed while the menu was open.
        if text.get(action.start..action.end) != Some(action.word.as_str()) {
            return;
        }
        let range = action.start..action.end;
        let replacement = action.replacement.clone();
        self.composer.update(cx, |input, cx| {
            // Select the word and replace the selection: an undoable edit
            // with the caret after the replacement (tdesktop restores the
            // old cursor; after the word is what macOS does).
            input.set_selected_range(range, cx);
            input.replace(replacement, window, cx);
            input.focus(window, cx);
        });
        let text = self.composer.read(cx).value().to_string();
        self.note_open_draft(true, cx);
        self.sync_spellcheck(&text, cx);
    }

    pub(super) fn on_spelling_learn(&mut self, action: &SpellingLearn, cx: &mut Context<Self>) {
        if self.spell.checker.learn(&action.word) == LearnedIn::App {
            self.save_app_words();
        }
        self.recheck_spelling(Some(&action.word), cx);
    }

    pub(super) fn on_spelling_unlearn(&mut self, action: &SpellingUnlearn, cx: &mut Context<Self>) {
        if self.spell.checker.unlearn(&action.word) == Some(LearnedIn::App) {
            self.save_app_words();
        }
        self.recheck_spelling(None, cx);
    }

    pub(super) fn on_spelling_ignore(&mut self, action: &SpellingIgnore, cx: &mut Context<Self>) {
        self.spell.checker.ignore(&action.word);
        self.recheck_spelling(Some(&action.word), cx);
    }

    /// Persist app-level words (`spellcheck_words.json`).
    fn save_app_words(&mut self) {
        let prefs = quill::settings::SpellcheckWords {
            words: self.spell.checker.app_words(),
        };
        quill::settings::save_spellcheck_words(&Self::appearance_paths(), &prefs);
    }

    /// The red wavy underlines, handed to the composer Textarea as text
    /// decorations, so the kit draws them in the text's own layout (each
    /// visual piece of a wrapped or mixed-direction word) and carries them
    /// across an edit until the re-check lands. Derived from the spelling
    /// state on every render of the field; the kit ignores an unchanged list.
    pub(super) fn sync_spellcheck_decorations(&self, cx: &mut App) {
        let decorations = self.spellcheck_decorations(cx);
        self.composer
            .update(cx, |state, cx| state.set_decorations(decorations, cx));
    }

    fn spellcheck_decorations(&self, cx: &App) -> Vec<TextDecoration> {
        if !self.chat_prefs.spellcheck_enabled
            || self.composer_ui.spelling.underlines.found.is_empty()
        {
            return Vec::new();
        }
        let input = self.composer.read(cx);
        // Only mark ranges that match the text on screen.
        let text = input.value();
        if text.as_ref() != self.composer_ui.spelling.underlines.text {
            return Vec::new();
        }
        // Like Telegram Desktop, code, links and mentions are not checked.
        let skip: Vec<std::ops::Range<usize>> = input
            .spans()
            .iter()
            .filter(|span| {
                matches!(
                    quill::composer_doc::ComposerTag::from_tag(span.tag()),
                    Some(
                        quill::composer_doc::ComposerTag::Code
                            | quill::composer_doc::ComposerTag::Pre(_)
                            | quill::composer_doc::ComposerTag::Link(_)
                            | quill::composer_doc::ComposerTag::Date(..)
                            | quill::composer_doc::ComposerTag::Mention(_)
                    )
                )
            })
            .map(|span| span.range())
            .collect();
        let style = HighlightStyle {
            underline: Some(UnderlineStyle {
                color: Some(danger().into()),
                thickness: px(1.),
                wavy: true,
            }),
            ..Default::default()
        };
        self.composer_ui
            .spelling
            .underlines
            .found
            .iter()
            .filter(|m| text.get(m.range()) == Some(m.word.as_str()))
            .filter(|m| !skip.iter().any(|r| r.start < m.end && m.start < r.end))
            .map(|m| TextDecoration::new(m.range(), style))
            .collect()
    }
}

/// A Textarea `context_menu` builder that may read the input's state.
///
/// The kit calls the builder from inside the input entity's own update
/// (`handle_right_click_menu` → `cx.defer_in`, which still holds the
/// entity), so reading the `TextareaState` there panics ("already being
/// updated"). Instead: hand the kit an empty menu (it shows nothing) and
/// build + show the real one at the click position once that update is
/// over. Right-click has already moved the caret to the clicked word.
pub(super) fn deferred_input_menu(
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&mut App) -> NativeMenu + 'static,
) -> NativeMenu {
    let position = window.mouse_position();
    window.defer(cx, move |window, cx| {
        build(cx).show(position, window, cx);
    });
    NativeMenu::new()
}

/// Suggestions, then Add to Dictionary / Ignore, for the misspelled word
/// under the caret (right-click moves the caret to the clicked spot) or
/// exactly selected; "Remove from Dictionary" for a word the user added.
fn spelling_menu_items(
    mut menu: NativeMenu,
    checker: &SpellChecker,
    text: &str,
    selection: std::ops::Range<usize>,
) -> NativeMenu {
    let Some(range) = word_at(text, selection.start) else {
        return menu;
    };
    if !selection.is_empty() && selection != range {
        return menu;
    }
    let word = text.get(range.clone()).unwrap_or_default().to_string();
    if checker.is_correct_now(&word) {
        if checker.is_learned(&word) {
            menu = menu
                .menu(
                    tr(keys::Q_MISC_REMOVE_FROM_DICTIONARY),
                    Box::new(SpellingUnlearn { word }),
                )
                .separator();
        }
        return menu;
    }
    let suggestions = checker.suggestions_now(&word, MAX_SUGGESTIONS);
    if suggestions.is_empty() {
        menu = menu.menu_with_disabled(
            tr(keys::Q_MISC_NO_GUESSES_FOUND),
            true,
            Box::new(SpellingIgnore { word: word.clone() }),
        );
    }
    for replacement in suggestions {
        menu = menu.menu(
            replacement.clone(),
            Box::new(SpellingReplace {
                start: range.start,
                end: range.end,
                word: word.clone(),
                replacement,
            }),
        );
    }
    menu.separator()
        .menu(
            tr(keys::Q_MISC_ADD_TO_DICTIONARY),
            Box::new(SpellingLearn { word: word.clone() }),
        )
        .menu(tr(keys::Q_MISC_IGNORE), Box::new(SpellingIgnore { word }))
        .separator()
}

/// The kit's default input menu items (a custom builder replaces them).
fn edit_menu_items(menu: NativeMenu, has_selection: bool, plain_paste: bool) -> NativeMenu {
    let menu = menu
        .menu_with_disabled(tr(keys::Q_MISC_CUT), !has_selection, Box::new(Cut))
        .menu_with_disabled(tr(keys::Q_MISC_COPY), !has_selection, Box::new(Copy))
        .menu(tr(keys::Q_MISC_PASTE), Box::new(Paste));
    let menu = if plain_paste {
        QuillApp::paste_plain_menu_item(menu)
    } else {
        menu
    };
    menu.separator()
        .menu(tr(keys::MAC_MENU_SELECT_ALL), Box::new(SelectAll))
}

// UI integration test (needs gpui-kit `test-support`, enabled by the
// `demo-capture` feature): `cargo test --features demo-capture --bin quill
// spellcheck_ui`.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::deferred_input_menu;
    use gpui_kit::component::Root;
    use gpui_kit::component::input::{Textarea, TextareaState};
    use gpui_kit::component::native_menu::NativeMenu;
    use gpui_kit::test::{TestSupportExt, TestWindowExt};
    use gpui_kit::{
        AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
        Styled, TestAppContext, Window, div, px, size,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    type Seen = Rc<RefCell<Option<(String, usize)>>>;

    /// A Textarea whose context-menu builder reads its own state, the way
    /// the composer's spelling menu does.
    struct Composer {
        input: Entity<TextareaState>,
        seen: Seen,
    }

    impl Render for Composer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let input = self.input.clone();
            let seen = self.seen.clone();
            div()
                .size_full()
                .p_4()
                .child(div().id("composer").test_support().w(px(400.)).child(
                    Textarea::new(&self.input).context_menu(move |_, window, cx| {
                        let input = input.clone();
                        let seen = seen.clone();
                        deferred_input_menu(window, cx, move |cx| {
                            let state = input.read(cx);
                            *seen.borrow_mut() = Some((state.value().to_string(), state.cursor()));
                            NativeMenu::new()
                        })
                    }),
                ))
        }
    }

    /// Regression: reading the TextareaState from the right-click menu
    /// builder aborted the app ("already being updated").
    #[gpui_kit::test]
    fn right_click_menu_reads_the_input_after_its_update(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let seen: Seen = Rc::new(RefCell::new(None));
        let handle = cx.open_window(size(px(640.), px(240.)), |window, cx| {
            let input = cx.new(|cx| TextareaState::new(window, cx));
            let seen = seen.clone();
            let view = cx.new(|_| Composer { input, seen });
            Root::new(view, window, cx)
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("composer", cx);
            window.input("teh speling", cx);
            assert!(seen.borrow().is_none());
            window.right_click("composer", cx);
        })
        .unwrap();
        cx.run_until_parked();
        let seen = seen.borrow().clone();
        let (text, cursor) = seen.expect("the menu builder ran");
        assert_eq!(text, "teh speling");
        assert!(cursor <= text.len());
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "spell_engine_tests.rs"]
mod engine_tests;
