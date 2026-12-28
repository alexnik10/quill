//! Reading a style file from disk: which one, how much of it, and what is
//! told about it.

use super::file::{FILE_LIMIT, Refused};
use super::notes::{Note, listed};
use super::{Loaded, Style};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The variable that names a style file to draw with, over the one chosen in
/// Settings.
pub const FILE_VARIABLE: &str = "QUILL_STYLE_FILE";

/// The file named by [`FILE_VARIABLE`]. Read once: it never changes after
/// launch.
pub fn named_file() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        std::env::var_os(FILE_VARIABLE)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
    })
    .clone()
}

/// Why the system did not give the file.
fn unreadable(error: std::io::Error) -> Refused {
    match error.kind() {
        std::io::ErrorKind::NotFound => Refused::Gone,
        _ => Refused::Unreadable(error.to_string()),
    }
}

/// The bytes of the file at `path`, or why it is not read. Blocks: call it
/// off the interface thread. Never more than the limit is read, whatever
/// the file says its size is, and a pipe or a device is not opened.
pub fn read(path: &Path) -> Result<Vec<u8>, Refused> {
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err(Refused::NotAFile);
    }
    read_open(std::fs::File::open(path).map_err(unreadable)?)
}

/// [`read`] for a file a person chose or Quill keeps: the file itself, never
/// what a link points to, also when a link takes its place meanwhile.
pub fn read_itself(path: &Path) -> Result<Vec<u8>, Refused> {
    let kind = std::fs::symlink_metadata(path).map_err(unreadable)?;
    if kind.is_symlink() {
        return Err(Refused::Link);
    }
    if !kind.is_file() {
        return Err(Refused::NotAFile);
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Without waiting, should it have become a pipe.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(unreadable)?;
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(Refused::NotAFile);
    }
    read_open(file)
}

fn read_open(file: std::fs::File) -> Result<Vec<u8>, Refused> {
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > FILE_LIMIT {
        return Err(Refused::TooLarge);
    }
    Ok(bytes)
}

/// Read and resolve the style file at `path`.
pub fn load(path: &Path) -> Result<Loaded, Refused> {
    Style::parse(&read(path)?)
}

/// What the log says about a file that was read: nothing for one without
/// notes that is used.
pub fn report(path: &Path, notes: Result<&[Note], &Refused>) -> Option<String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match notes {
        Ok([]) => None,
        Ok(notes) => Some(format!("Style file {name}:{}", listed(notes))),
        Err(refused) => Some(format!("Style file {name} is not used: {refused}")),
    }
}

/// The longest file name shown in a sentence, in characters.
const NAME_SHOWN: usize = 48;

/// The name of the file at `path` as a sentence shows it. A stranger chose it:
/// without line breaks and marks nobody sees, which can turn the rest of the
/// sentence around, and cut in its middle where it is very long, so that its
/// ending stays.
pub fn shown_file_name(path: &Path) -> String {
    shown_words(&path.file_name().unwrap_or_default().to_string_lossy())
}

/// Any words a stranger chose, as [`shown_file_name`] shows the name of a file.
pub fn shown_words(words: &str) -> String {
    let unseen = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                | '\u{e0000}'..='\u{e007f}')
    };
    let name: Vec<char> = words.chars().filter(|c| !unseen(*c)).collect();
    let shown: String = if name.len() <= NAME_SHOWN {
        name.into_iter().collect()
    } else {
        let end = 16;
        let begin = NAME_SHOWN - end - 1;
        let tail = name.len() - end;
        let kept = name
            .iter()
            .enumerate()
            .filter(|(ix, _)| *ix < begin || *ix >= tail);
        let mut shown: String = kept.map(|(_, c)| *c).collect();
        let cut = shown
            .char_indices()
            .nth(begin)
            .map_or(shown.len(), |(at, _)| at);
        shown.insert(cut, '…');
        shown
    };
    crate::text::isolate(&shown)
}
