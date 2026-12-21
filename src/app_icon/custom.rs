//! A custom app icon: a picture the person chose, kept as a square PNG in
//! the app's data folder (`app_icons/`), named by its content so a new
//! picture never shows an old one from a cache. The file's name is stored
//! in `AppearancePrefs::app_icon_custom`.
#![deny(clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

/// The side of the stored picture, px: enough for the Dock at 2x.
pub const SIDE: u32 = 512;

/// The largest file accepted, so a mistaken pick of a huge file does not
/// sit decoding for long.
pub const MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;

/// The folder under the app's data root that holds the pictures.
pub const FOLDER: &str = "app_icons";

const PREFIX: &str = "custom-";
const SUFFIX: &str = ".png";
/// Hex digits of the content hash in a file name.
const HASH_DIGITS: usize = 16;

/// Maximum decoded image width or height accepted from a user-picked file,
/// guarding against pixel-dimension decompression bombs.
#[cfg(feature = "ui")]
const MAX_SOURCE_DIMENSION: u32 = 8192;

/// Maximum decoded pixel allocation accepted by `image` before resizing.
#[cfg(feature = "ui")]
const MAX_DECODE_ALLOC: u64 = 128 * 1024 * 1024;

#[cfg(feature = "ui")]
static NEXT_TMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Why a picture could not become the icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// The file could not be read.
    Read,
    /// Over [`MAX_SOURCE_BYTES`].
    TooLarge,
    /// Not a picture this build can decode.
    NotAPicture,
    /// The copy could not be written.
    Write,
}

/// The folder of custom pictures under `app_root`.
pub fn folder(app_root: &Path) -> PathBuf {
    app_root.join(FOLDER)
}

/// Whether `name` is a file name [`import`] writes: `custom-<hex>.png`,
/// nothing else, so a hand-edited setting cannot point outside the folder.
pub fn is_file_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(SUFFIX))
        .is_some_and(|hash| {
            hash.len() == HASH_DIGITS && hash.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

/// The stored picture's path, for a stored name that is one.
pub fn path(app_root: &Path, name: &str) -> Option<PathBuf> {
    is_file_name(name).then(|| folder(app_root).join(name))
}

/// The file name for a picture's PNG bytes.
pub fn file_name(png: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(png);
    let hex: String = digest
        .iter()
        .take(HASH_DIGITS / 2)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{PREFIX}{hex}{SUFFIX}")
}

/// Any picture's bytes as the icon's PNG: the centred square, scaled to
/// [`SIDE`] px, transparency kept.
#[cfg(feature = "ui")]
pub fn square_png(bytes: &[u8]) -> Result<Vec<u8>, ImportError> {
    // A decoder panic on a damaged file is a picture that cannot be read.
    crate::thread_guard::run_guarded(|| decode_square_png(bytes))
        .unwrap_or(Err(ImportError::NotAPicture))
}

#[cfg(feature = "ui")]
fn decode_square_png(bytes: &[u8]) -> Result<Vec<u8>, ImportError> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ImportError::NotAPicture)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|err| match err {
            image::ImageError::Limits(_) => ImportError::TooLarge,
            _ => ImportError::NotAPicture,
        })?
        .into_rgba8();
    let side = decoded.width().min(decoded.height());
    if side == 0 {
        return Err(ImportError::NotAPicture);
    }
    let x = (decoded.width() - side) / 2;
    let y = (decoded.height() - side) / 2;
    let square = image::imageops::crop_imm(&decoded, x, y, side, side).to_image();
    let scaled =
        image::imageops::resize(&square, SIDE, SIDE, image::imageops::FilterType::Lanczos3);
    let mut png = Vec::new();
    scaled
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|_| ImportError::Write)?;
    Ok(png)
}

/// Make the picture at `source` the custom icon's file in `folder`: read,
/// square and scale it, and write it under its content name (through a
/// unique temporary file, so a half-written picture is never found and
/// concurrent imports never clobber one another). Returns the name to
/// store. Slow: run off the UI thread.
#[cfg(feature = "ui")]
pub fn import(folder: &Path, source: &Path) -> Result<String, ImportError> {
    use std::io::Read as _;
    let file = std::fs::File::open(source).map_err(|_| ImportError::Read)?;
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ImportError::Read)?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(ImportError::TooLarge);
    }
    let png = square_png(&bytes)?;
    let name = file_name(&png);
    std::fs::create_dir_all(folder).map_err(|_| ImportError::Write)?;
    let target = folder.join(&name);
    if target.is_file() {
        return Ok(name);
    }
    let temp = format!(
        ".tmp-{}-{}.partial",
        std::process::id(),
        NEXT_TMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let partial = folder.join(temp);
    if std::fs::write(&partial, &png).is_err() {
        let _ = std::fs::remove_file(&partial);
        return Err(ImportError::Write);
    }
    if std::fs::rename(&partial, &target).is_err() {
        let _ = std::fs::remove_file(&partial);
        if target.is_file() {
            return Ok(name);
        }
        return Err(ImportError::Write);
    }
    Ok(name)
}

/// Delete the pictures in `folder` other than `keep` (earlier choices and
/// leftovers of an import that stopped). Best effort: a file that cannot
/// go now goes on a later import.
pub fn remove_others(folder: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let ours = name.starts_with(PREFIX);
        if ours && name != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
