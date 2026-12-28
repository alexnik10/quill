//! A folder of files a person gave names to, one file per name: custom
//! themes (`app_theme::store`) and style files (`style::store`). The name
//! shown is the file's name without its ending.
#![deny(clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

const NAME_LIMIT: usize = 64;

/// One kind of such files.
#[derive(Clone, Copy, Debug)]
pub struct NamedFiles {
    /// The ending, without its dot.
    pub extension: &'static str,
    /// The name of a file whose own name has nothing usable in it.
    pub unnamed: &'static str,
}

impl NamedFiles {
    /// A name safe as a file name on every platform: letters, digits,
    /// spaces, `-`, `_`, `(`, `)` and `.` (not leading), at most 64
    /// characters, trimmed.
    pub fn clean_name(self, name: &str) -> String {
        let kept: String = name
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')' | '.'))
            .take(NAME_LIMIT)
            .collect();
        let trimmed = kept.trim().trim_start_matches('.').trim();
        if trimmed.is_empty() {
            self.unnamed.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// The name for a file from elsewhere: its stem, cleaned.
    pub fn name_from_path(self, path: &Path) -> String {
        self.clean_name(
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default(),
        )
    }

    pub fn path(self, dir: &Path, name: &str) -> PathBuf {
        dir.join(format!("{}.{}", self.clean_name(name), self.extension))
    }

    /// `name`, or "name 2", "name 3"… so it does not replace one in
    /// `taken` (compared without case, as on case-insensitive file systems).
    pub fn unique_name(self, name: &str, taken: &[String]) -> String {
        let base = self.clean_name(name);
        let free = |candidate: &str| !taken.iter().any(|t| t.eq_ignore_ascii_case(candidate));
        if free(&base) {
            return base;
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|c| free(c))
            .unwrap_or(base)
    }

    /// The names in `dir`, sorted without case.
    pub fn list(self, dir: &Path) -> Vec<String> {
        let Ok(read) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some(self.extension))
            .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(String::from))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }
}
