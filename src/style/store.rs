//! The styles a person imported or began: `styles/` in Quill's data folder,
//! next to `themes/`, one `.quill-style` file each. The settings refer to one
//! by its name, which is the file's name.
//!
//! Everything here blocks: call it off the interface thread.

use super::file::Refused;
use super::{Loaded, Style, load};
use crate::lang::{keys, tr};
use crate::layout_style::LayoutStyle;
use crate::named_files::NamedFiles;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub const EXTENSION: &str = "quill-style";
const STYLES: NamedFiles = NamedFiles {
    extension: EXTENSION,
    unnamed: "Style",
};
/// The longest name made here, so that " 2" and the ending still fit in what
/// every file system takes.
const NAME_CHARS: usize = 56;
const NAME_BYTES: usize = 120;

/// A style of the folder: what its file gives now.
#[derive(Clone, Debug)]
pub struct StoredStyle {
    pub name: String,
    pub read: Result<Loaded, Refused>,
}

/// Why a file was not taken in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    Refused(Refused),
    NotSaved(NotWritten),
}

/// Why the folder did not take a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotWritten {
    Full,
    NotAllowed,
    /// The system's own words.
    Other(String),
}

impl From<std::io::Error> for NotWritten {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::Full,
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Self::NotAllowed,
            _ => Self::Other(error.to_string()),
        }
    }
}

impl NotWritten {
    /// Why, in the interface language: what follows a colon.
    pub fn sentence(&self) -> String {
        match self {
            Self::Full => tr(keys::Q_STYLE_SAVE_FULL).to_string(),
            Self::NotAllowed => tr(keys::Q_STYLE_SAVE_NOT_ALLOWED).to_string(),
            Self::Other(reason) => reason.clone(),
        }
    }
}

/// The folder, under the app's settings root.
pub fn folder(settings_root: &Path) -> PathBuf {
    settings_root.join("styles")
}

/// Names Windows keeps for devices, with any ending.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim();
    let numbered = |prefix: &str| {
        stem.get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
            && stem.chars().count() == 4
            && stem
                .chars()
                .last()
                .is_some_and(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'))
    };
    ["con", "prn", "aux", "nul", "conin$", "conout$"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || numbered("com")
        || numbered("lpt")
}

/// `text` as the name of a style: safe to show and as a file name on every
/// system, whatever a file from a stranger says.
pub fn tidy_name(text: &str) -> String {
    let ends = [' ', '.'];
    let cleaned = STYLES.clean_name(text);
    // A mix such as ". . a" too, which cleaning takes only half of.
    let kept = cleaned.trim_matches(ends);
    let whole = match kept {
        "" => STYLES.unnamed.to_string(),
        kept if reserved(kept) => format!("{} {kept}", STYLES.unnamed),
        kept => kept.to_string(),
    };
    let mut name = String::new();
    for c in whole.chars().take(NAME_CHARS) {
        if name.len() + c.len_utf8() > NAME_BYTES {
            break;
        }
        name.push(c);
    }
    name.truncate(name.trim_end_matches(ends).len());
    name
}

/// Whether `name` can be a file of the folder, so that a name from the
/// settings file never leads out of it.
pub fn is_name(name: &str) -> bool {
    STYLES.clean_name(name) == name && !name.ends_with('.') && !reserved(name)
}

/// The file of the style `name`.
pub fn path(folder: &Path, name: &str) -> PathBuf {
    STYLES.path(folder, name)
}

/// Read the style `name`.
pub fn read(folder: &Path, name: &str) -> Result<Loaded, Refused> {
    if !is_name(name) {
        return Err(Refused::Gone);
    }
    Style::parse(&load::read_itself(&path(folder, name))?)
}

/// Every style of the folder, by name.
pub fn list(folder: &Path) -> Vec<StoredStyle> {
    STYLES
        .list(folder)
        .into_iter()
        .filter(|name| is_name(name))
        .map(|name| StoredStyle {
            read: read(folder, &name),
            name,
        })
        .collect()
}

/// Take in the file at `source`: checked first, then copied as it is, byte
/// for byte. Its own name is used, or else the file's; like an imported theme,
/// it never replaces one of the same name but becomes "name 2".
pub fn import(folder: &Path, source: &Path) -> Result<StoredStyle, ImportError> {
    let bytes = load::read_itself(source).map_err(ImportError::Refused)?;
    let loaded = Style::parse(&bytes).map_err(ImportError::Refused)?;
    let name = match loaded.style.name() {
        Some(name) => name.to_string(),
        None => tidy_name(&STYLES.name_from_path(source)),
    };
    add(folder, &name, |_| bytes)
        .map(|name| StoredStyle {
            name,
            read: Ok(loaded),
        })
        .map_err(ImportError::NotSaved)
}

/// Begin a style: `base` written out with every value and its help.
pub fn begin(folder: &Path, base: LayoutStyle, name: &str) -> Result<StoredStyle, NotWritten> {
    let written = |name: &str| Style::built_in(base).to_file(name).into_bytes();
    let name = add(folder, &tidy_name(name), written)?;
    let read = read(folder, &name);
    Ok(StoredStyle { name, read })
}

/// Write a new file, whole or not at all, under `name` or the first free
/// name after it.
fn add(
    folder: &Path,
    name: &str,
    bytes: impl FnOnce(&str) -> Vec<u8>,
) -> Result<String, NotWritten> {
    std::fs::create_dir_all(folder)?;
    let mut taken = STYLES.list(folder);
    let name = loop {
        let free = STYLES.unique_name(name, &taken);
        // What the system takes for the same name counts, too.
        if std::fs::symlink_metadata(path(folder, &free)).is_err() {
            break free;
        }
        taken.push(free);
    };
    crate::settings::write_bytes_atomic(&path(folder, &name), &bytes(&name))?;
    Ok(name)
}

/// Delete the style's file. One that is gone already is no error.
pub fn remove(folder: &Path, name: &str) -> Result<(), NotWritten> {
    if !is_name(name) {
        return Ok(());
    }
    match std::fs::remove_file(path(folder, name)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}
