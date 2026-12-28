//! The style file in use, the one `QUILL_STYLE_FILE` names or the one chosen
//! in Settings: read at start and again each time a Quill window comes to the
//! front, off the interface thread (docs/decisions/style-files.md).

use super::*;
use quill::locks::lock_or_recover;
use quill::style::start::StartWith;
use quill::style::{Loaded, Note, Refused, Style, store};
use quill::thread_guard::spawn_guarded;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// Which file the style in use comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) enum StyleSource {
    /// Named by `QUILL_STYLE_FILE`: wins over the choice in Settings.
    Variable(PathBuf),
    /// Chosen in Settings, by its name in the folder of styles.
    Stored { folder: PathBuf, name: String },
}

impl StyleSource {
    /// The one the settings ask for, with the file `named` by the variable.
    pub(super) fn of(prefs: &AppearancePrefs, named: Option<PathBuf>) -> Option<Self> {
        match (prefs.start_with, named, &prefs.style_name) {
            (StartWith::Classic, _, _) => None,
            (StartWith::Stored, Some(path), _) => Some(Self::Variable(path)),
            (StartWith::Stored, None, Some(name)) => Some(Self::Stored {
                folder: QuillApp::styles_folder(),
                name: name.clone(),
            }),
            (StartWith::Stored, None, None) => None,
        }
    }

    pub(super) fn path(&self) -> PathBuf {
        match self {
            Self::Variable(path) => path.clone(),
            Self::Stored { folder, name } => store::path(folder, name),
        }
    }

    fn bytes(&self) -> Result<Vec<u8>, Refused> {
        match self {
            Self::Variable(path) => quill::style::read(path),
            Self::Stored { .. } => quill::style::read_itself(&self.path()),
        }
    }
}

/// Stage of the style file. `Following` owns the task that reads it: leaving
/// the stage ends the reading, and there is one reader at a time.
#[derive(Default)]
pub(in crate::ui) enum StyleFile {
    /// Classic or Floating: nothing is read.
    #[default]
    None,
    Following {
        source: StyleSource,
        said: Said,
        _task: Task<()>,
    },
}

/// What the last read of the file had to say.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) enum Said {
    /// It is not read yet.
    Nothing,
    Notes(Vec<Note>),
    /// Not used. The last good style stays, or the layout when there was none.
    Refused(Refused),
}

impl StyleFile {
    pub(super) fn source(&self) -> Option<&StyleSource> {
        match self {
            Self::None => None,
            Self::Following { source, .. } => Some(source),
        }
    }
}

/// What a read found, to tell a changed file from the same one. The text
/// itself is not kept.
#[derive(Clone, PartialEq, Eq)]
enum Seen {
    Text(u64),
    Refused(Refused),
}

/// One read of the file that found something new.
struct Reading {
    seen: Seen,
    loaded: Result<Loaded, Refused>,
}

/// Read the file, or `None` when it is as `before`. Blocks.
fn read_if_changed(source: &StyleSource, before: Option<&Seen>) -> Option<Reading> {
    let bytes = source.bytes();
    let seen = match &bytes {
        Ok(bytes) => {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            Seen::Text(hasher.finish())
        }
        Err(refused) => Seen::Refused(refused.clone()),
    };
    if before == Some(&seen) {
        return None;
    }
    let loaded = bytes.and_then(|bytes| Style::parse(&bytes));
    let notes = loaded.as_ref().map(|loaded| loaded.notes.as_slice());
    if let Some(report) = quill::style::report(&source.path(), notes) {
        // Not `eprintln!`, which panics when nothing reads the other end.
        let _ = writeln!(std::io::stderr(), "{report}");
        quill::advanced::debug_mode::style_log(&report);
    }
    Some(Reading { seen, loaded })
}

/// A style being read while the app starts.
struct Early {
    source: StyleSource,
    style: Arc<OnceLock<Option<Arc<Style>>>>,
}

static EARLY: Mutex<Option<Early>> = Mutex::new(None);

/// Begin reading the file while the window is still being made, so its first
/// frame can have the style. The first call starts the read, a later one takes
/// what is there; nothing waits for it, whatever the disk does.
pub(super) fn early_style(source: Option<StyleSource>) -> Option<Arc<Style>> {
    let source = source?;
    let mut early = lock_or_recover(&EARLY);
    if let Some(early) = early.as_ref().filter(|early| early.source == source) {
        return early.style.get().cloned().flatten();
    }
    let style = Arc::new(OnceLock::new());
    let (reading, read) = (source.clone(), style.clone());
    // Without a thread the watcher reads it a little later.
    let _ = spawn_guarded("quill-style-file", move || {
        // Silent: the watcher reads it again and reports.
        let loaded = reading.bytes().and_then(|bytes| Style::parse(&bytes));
        let _ = read.set(loaded.ok().map(|loaded| loaded.style));
    });
    *early = Some(Early { source, style });
    None
}

impl QuillApp {
    /// Follow the file the settings ask for now. Every change of them comes
    /// through here, so what is followed cannot disagree with them.
    pub(super) fn sync_style_file(&mut self, cx: &mut Context<Self>) {
        let styles = &self.preferences.styles;
        let wanted = StyleSource::of(&self.appearance, styles.named.clone());
        let followed = styles.file.source();
        if wanted.as_ref() == followed {
            return;
        }
        // At start the style was read early; it is not another file's.
        let early = followed.is_none() && self.appearance.style.is_some();
        let Some(source) = wanted else {
            self.preferences.styles.file = StyleFile::None;
            self.appearance.style = None;
            return;
        };
        if !early {
            self.appearance.style = self.known_style(&source);
        }
        self.follow_style_file(source, cx);
    }

    /// Read the file now and whenever a window comes to the front.
    fn follow_style_file(&mut self, source: StyleSource, cx: &mut Context<Self>) {
        let file = source.clone();
        // screen-scope: the style is the app's, whichever account is on screen.
        let task = cx.spawn(async move |this, cx| {
            let mut seen = None;
            loop {
                // Taken before the read, so a window that comes to the front
                // meanwhile asks for another one.
                let epoch = quill::wake::STYLE_FILE.epoch();
                let (file, before) = (file.clone(), seen.clone());
                let reading = cx
                    .background_executor()
                    .spawn(async move { read_if_changed(&file, before.as_ref()) })
                    .await;
                if let Some(reading) = reading {
                    seen = Some(reading.seen);
                    let taken = this.update(cx, |app, cx| app.take_style(reading.loaded, cx));
                    if taken.is_err() {
                        return;
                    }
                }
                quill::wake::STYLE_FILE.wait_since(epoch).await;
            }
        });
        self.preferences.styles.file = StyleFile::Following {
            source,
            said: Said::Nothing,
            _task: task,
        };
    }

    /// Draw with what was read, and keep what there is to say about it.
    fn take_style(&mut self, loaded: Result<Loaded, Refused>, cx: &mut Context<Self>) {
        let loaded = loaded.map(|mut loaded| {
            let font = loaded.style.font();
            if !font.is_empty() && !crate::ui::appearance_power::has_font(font, cx) {
                loaded.font_is_missing();
            }
            loaded
        });
        let StyleFile::Following { source, said, .. } = &mut self.preferences.styles.file else {
            return;
        };
        let stored = matches!(source, StyleSource::Stored { .. });
        let style = match loaded {
            Ok(Loaded { style, notes, .. }) => {
                *said = Said::Notes(notes);
                Some(style)
            }
            Err(refused) => {
                *said = Said::Refused(refused);
                None
            }
        };
        cx.notify();
        let Some(style) = style else {
            return;
        };
        // The stored layout goes with the chosen style, also when an edit
        // gives it another base: it is what is left once the file is gone.
        let base = style.base();
        let rebased = stored && self.appearance.layout != base;
        if rebased || self.appearance.style.as_ref() != Some(&style) {
            let source = match rebased {
                true => AppearanceSource::Setting,
                false => AppearanceSource::StyleFile,
            };
            self.change_appearance(source, cx, |appearance| {
                appearance.style = Some(style);
                if rebased {
                    appearance.layout = base;
                }
            });
        }
    }

    /// What there is to say about the file that is followed.
    #[cfg(test)]
    pub(super) fn style_notes_for_tests(&self) -> Vec<quill::style::Note> {
        match &self.preferences.styles.file {
            StyleFile::Following {
                said: Said::Notes(notes),
                ..
            } => notes.clone(),
            _ => Vec::new(),
        }
    }

    /// Follow the file at `path` as if the variable named it, from a new
    /// read on.
    #[cfg(test)]
    pub(in crate::ui) fn follow_named_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.preferences.styles.named = Some(path);
        self.preferences.styles.file = StyleFile::None;
        self.sync_style_file(cx);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_list_tests.rs"]
mod list_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_message_tests.rs"]
mod message_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_bar_tests.rs"]
mod bar_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "time_and_gradient_tests.rs"]
mod time_and_gradient_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "signed_picture_tests.rs"]
mod signed_picture_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_controls_tests.rs"]
mod controls_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "filled_icon_tests.rs"]
mod filled_icon_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_motion_tests.rs"]
mod motion_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "style_file_picture_tests.rs"]
mod picture_tests;
