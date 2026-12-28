//! Custom themes on disk: one `.tdesktop-theme` file per theme in the
//! app's `themes` folder, named after the theme. Importing copies the file
//! there, the editor saves there, and the appearance prefs refer to a
//! theme by its name.

use super::file::{ThemeFile, ThemeFileError};
use crate::named_files::NamedFiles;
use std::path::{Path, PathBuf};

pub const EXTENSION: &str = "tdesktop-theme";
const THEMES: NamedFiles = NamedFiles {
    extension: EXTENSION,
    unnamed: "Custom theme",
};

/// The folder custom themes live in, under the app's settings root.
pub fn themes_dir(settings_root: &Path) -> PathBuf {
    settings_root.join("themes")
}

/// A theme name safe as a file name ([`NamedFiles::clean_name`]). Empty
/// names become "Custom theme".
pub fn clean_name(name: &str) -> String {
    THEMES.clean_name(name)
}

/// The theme name for an imported file: its stem, cleaned.
pub fn name_from_path(path: &Path) -> String {
    THEMES.name_from_path(path)
}

pub fn theme_path(dir: &Path, name: &str) -> PathBuf {
    THEMES.path(dir, name)
}

/// `name`, or the first free "name 2", "name 3"…
pub fn unique_name(name: &str, taken: &[String]) -> String {
    THEMES.unique_name(name, taken)
}

/// The custom theme names in `dir`, sorted without case.
pub fn list(dir: &Path) -> Vec<String> {
    THEMES.list(dir)
}

/// Why a custom theme could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    Io(String),
    File(ThemeFileError),
}

impl StoreError {
    pub fn note(&self) -> String {
        match self {
            StoreError::Io(why) => format!("Couldn't access the theme file: {why}"),
            StoreError::File(err) => err.note(),
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> Self {
        StoreError::Io(err.to_string())
    }
}

/// Read and parse a theme file anywhere on disk.
pub fn read(path: &Path) -> Result<ThemeFile, StoreError> {
    let len = std::fs::metadata(path)?.len();
    if len > super::file::THEME_FILE_LIMIT as u64 {
        return Err(StoreError::File(ThemeFileError::TooLarge));
    }
    ThemeFile::parse(&std::fs::read(path)?).map_err(StoreError::File)
}

/// Load the custom theme `name`.
pub fn load(dir: &Path, name: &str) -> Result<ThemeFile, StoreError> {
    read(&theme_path(dir, name))
}

/// Write `file` as the custom theme `name`, replacing one of that name.
/// The file is written next to its final path and renamed over it, so a
/// crash never leaves half a theme.
pub fn save(dir: &Path, name: &str, file: &ThemeFile) -> Result<PathBuf, StoreError> {
    std::fs::create_dir_all(dir)?;
    let path = theme_path(dir, name);
    let temp = path.with_extension(format!("{EXTENSION}.part"));
    std::fs::write(&temp, file.to_zip())?;
    crate::fs_retry::rename_retrying(&temp, &path, crate::fs_retry::SHORT)?;
    Ok(path)
}

pub fn delete(dir: &Path, name: &str) -> Result<(), StoreError> {
    std::fs::remove_file(theme_path(dir, name))?;
    Ok(())
}

/// Import the theme file at `source` as a custom theme named after it
/// (made unique among `taken`). Returns the name it was saved under.
pub fn import(
    dir: &Path,
    source: &Path,
    taken: &[String],
) -> Result<(String, ThemeFile), StoreError> {
    let file = read(source)?;
    if !file.sets_known_keys() {
        return Err(StoreError::File(ThemeFileError::NothingToApply));
    }
    let name = unique_name(&name_from_path(source), taken);
    save(dir, &name, &file)?;
    Ok((name, file))
}
