//! A downloaded sprite pack: `config.json` (the emoji → cell index) and
//! `emoji_<n>.webp` sheets, unpacked from the release zip (tdesktop
//! `UnpackBlob` + `lib_ui/ui/emoji_config.cpp` `LoadSprites`).
#![deny(clippy::indexing_slicing)]

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The pack format this build reads.
pub const PACK_VERSION: u32 = 1;

/// Upper bound for one file inside a pack.
const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

/// Upper bound across all files unpacked from one zip (guards against
/// zip bombs in user-supplied packs).
const MAX_TOTAL_UNPACKED_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum pixel edge and total pixel count of a single sprite sheet.
/// Keeps a crafted WebP header from asking for a huge RGBA allocation.
pub const MAX_SHEET_EDGE: u32 = 4096;
pub const MAX_SHEET_PIXELS: u64 = 4096 * 4096;

/// Maximum length (in Unicode scalar values) of an optional pack display name.
const MAX_PACK_NAME_CHARS: usize = 48;

/// Where an emoji sits: sheet number and cell within the sheet (row-major).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub sheet: u16,
    pub index: u16,
}

#[derive(serde::Deserialize)]
struct Config {
    version: u32,
    #[serde(default)]
    name: Option<String>,
    cell: u32,
    columns: u32,
    rows: u32,
    sheets: u32,
    index: HashMap<String, (u16, u16)>,
}

/// A parsed `config.json`.
#[derive(Debug)]
pub struct SpritePack {
    /// Optional user-facing pack name from `config.json` (sanitized).
    pub name: Option<Box<str>>,
    /// Edge of one cell in pixels.
    pub cell: u32,
    pub columns: u32,
    pub rows: u32,
    pub sheets: u16,
    /// Keyed by the emoji without U+FE0F.
    index: HashMap<Box<str>, Cell>,
}

fn clean_pack_name(raw: Option<String>) -> Option<Box<str>> {
    let raw = raw?;
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_PACK_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.into())
}

impl SpritePack {
    /// Parse and vet a `config.json`. Entries pointing outside the sheets
    /// are dropped rather than failing the pack.
    pub fn parse(json: &[u8]) -> Option<Self> {
        let config: Config = serde_json::from_slice(json).ok()?;
        if config.version != PACK_VERSION
            || !(16..=256).contains(&config.cell)
            || !(1..=64).contains(&config.columns)
            || !(1..=64).contains(&config.rows)
            || !(1..=64).contains(&config.sheets)
        {
            return None;
        }
        let per_sheet = config.columns * config.rows;
        let sheets = u16::try_from(config.sheets).ok()?;
        let index = config
            .index
            .into_iter()
            .filter(|(key, (sheet, cell))| {
                !key.is_empty() && *sheet < sheets && u32::from(*cell) < per_sheet
            })
            .map(|(key, (sheet, index))| (key.into_boxed_str(), Cell { sheet, index }))
            .collect();
        Some(Self {
            name: clean_pack_name(config.name),
            cell: config.cell,
            columns: config.columns,
            rows: config.rows,
            sheets,
            index,
        })
    }

    /// The cell of `key`, an emoji with U+FE0F already removed.
    pub fn get(&self, key: &str) -> Option<Cell> {
        self.index.get(key).copied()
    }

    /// The cell of an emoji as typed, with or without U+FE0F.
    pub fn lookup(&self, emoji: &str) -> Option<Cell> {
        if emoji.contains('\u{fe0f}') {
            self.get(&emoji.replace('\u{fe0f}', ""))
        } else {
            self.get(emoji)
        }
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Pixel origin of cell `index` in its sheet.
    pub fn cell_origin(&self, index: u16) -> (u32, u32) {
        let index = u32::from(index);
        let columns = self.columns.max(1);
        ((index % columns) * self.cell, (index / columns) * self.cell)
    }

    /// Load the pack in `dir`, if it is complete.
    pub fn load(dir: &Path) -> Option<Self> {
        let pack = Self::parse(&std::fs::read(dir.join("config.json")).ok()?)?;
        (0..pack.sheets)
            .all(|n| sheet_path(dir, n).is_file())
            .then_some(pack)
    }
}

pub fn sheet_path(dir: &Path, sheet: u16) -> PathBuf {
    dir.join(format!("emoji_{sheet}.webp"))
}

/// Whether `dir` holds a complete pack (tdesktop `SetIsReady`).
pub fn is_ready(dir: &Path) -> bool {
    SpritePack::load(dir).is_some()
}

/// Only these names are taken out of a pack (tdesktop `GoodSetPartName`);
/// none can climb out of the target folder.
fn good_part_name(name: &str) -> bool {
    name == "config.json"
        || name == "LICENSE.txt"
        || name
            .strip_prefix("emoji_")
            .and_then(|rest| rest.strip_suffix(".webp"))
            .is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    #[error("The downloaded emoji set is damaged.")]
    Invalid,
    #[error("Couldn't save the emoji set: {0}")]
    Io(#[from] std::io::Error),
}

/// Whether `bytes` is a WebP image whose dimensions stay within the
/// sprite-sheet bounds (`MAX_SHEET_EDGE` / `MAX_SHEET_PIXELS`).
pub fn valid_sheet_bytes(bytes: &[u8]) -> bool {
    let header_ok =
        bytes.len() >= 12 && bytes.get(0..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    #[cfg(feature = "ui")]
    {
        if !header_ok {
            return false;
        }
        let read = crate::thread_guard::run_guarded(|| {
            image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::WebP)
                .into_dimensions()
                .ok()
        });
        let Some((width, height)) = read.flatten() else {
            return false;
        };
        width > 0
            && height > 0
            && width <= MAX_SHEET_EDGE
            && height <= MAX_SHEET_EDGE
            && u64::from(width).saturating_mul(u64::from(height)) <= MAX_SHEET_PIXELS
    }
    #[cfg(not(feature = "ui"))]
    {
        header_ok
    }
}

/// Serializes directory swaps and removals so overlapping installs or
/// uninstalls of a pack never race each other's renames.
static SWAP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Unpack `zip` into `dir`, replacing what was there. The files go to a
/// sibling temp folder first, which is renamed into place only once the
/// pack in it loads, so `dir` never holds half a pack.
pub fn unpack(zip: &[u8], dir: &Path) -> Result<(), UnpackError> {
    unpack_with(zip, dir, false)
}

/// Unpack a user-supplied custom pack `zip` into `dir`. In addition to
/// [`unpack`]'s checks, requires at least one emoji mapping and valid
/// bounded WebP sheets.
pub fn unpack_custom(zip: &[u8], dir: &Path) -> Result<(), UnpackError> {
    unpack_with(zip, dir, true)
}

/// Delete an unpacked pack directory if it exists.
pub fn remove(dir: &Path) -> std::io::Result<()> {
    let _swap = SWAP.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn unpack_with(zip: &[u8], dir: &Path, strict_custom: bool) -> Result<(), UnpackError> {
    let parent = dir.parent().ok_or(UnpackError::Invalid)?;
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(UnpackError::Invalid)?;
    std::fs::create_dir_all(parent)?;
    // Each call has its own folders: a download of this set finishing while
    // another install of it starts would otherwise wipe the other's files.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}.{serial}.part", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let result = extract(zip, &tmp).and_then(|()| {
        let Some(pack) = SpritePack::load(&tmp) else {
            return Err(UnpackError::Invalid);
        };
        if strict_custom {
            if pack.is_empty() {
                return Err(UnpackError::Invalid);
            }
            for sheet in 0..pack.sheets {
                let bytes = std::fs::read(sheet_path(&tmp, sheet))?;
                if !valid_sheet_bytes(&bytes) {
                    return Err(UnpackError::Invalid);
                }
            }
        }
        // Move the old pack aside rather than deleting it first, so a
        // failed rename puts it back.
        let old = parent.join(format!(".{name}.{serial}.old"));
        let _ = std::fs::remove_dir_all(&old);
        // One swap at a time, so two installs of a set never rename `dir`
        // between each other's move-aside and move-in.
        let _swap = SWAP.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let had_old = crate::fs_retry::rename_retrying(dir, &old, crate::fs_retry::LONG).is_ok();
        if let Err(err) = crate::fs_retry::rename_retrying(&tmp, dir, crate::fs_retry::LONG) {
            if had_old {
                let _ = crate::fs_retry::rename_retrying(&old, dir, crate::fs_retry::LONG);
            }
            return Err(err.into());
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

/// If the archive has no top-level `config.json` but wraps its files inside
/// one top-level folder (as macOS Finder / Windows Explorer do when zipping
/// a folder), return that `"<folder>/"` prefix.
fn single_root_prefix(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>) -> Option<String> {
    let mut found: Option<String> = None;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        if name == "config.json" {
            return None;
        }
        if let Some(root) = name.strip_suffix("/config.json")
            && !root.is_empty()
            && !root.contains('/')
            && !root.contains('\\')
            && root != ".."
            && root != "."
            && root != "__MACOSX"
        {
            if found.is_some() {
                return None;
            }
            found = Some(format!("{root}/"));
        }
    }
    found
}

fn extract(zip: &[u8], dir: &Path) -> Result<(), UnpackError> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|_| UnpackError::Invalid)?;
    let prefix = single_root_prefix(&mut archive);
    let mut total_written: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|_| UnpackError::Invalid)?;
        if entry.is_dir() {
            continue;
        }
        let Ok(raw_name) = entry.name().map(|n| n.to_string()) else {
            continue;
        };
        let name = match &prefix {
            Some(p) => match raw_name.strip_prefix(p.as_str()) {
                Some(rest) => rest,
                None => continue,
            },
            None => raw_name.as_str(),
        };
        if !good_part_name(name) {
            continue;
        }
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(UnpackError::Invalid);
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| UnpackError::Invalid)?;
        let len = bytes.len() as u64;
        if len > MAX_ENTRY_BYTES {
            return Err(UnpackError::Invalid);
        }
        total_written = total_written.saturating_add(len);
        if total_written > MAX_TOTAL_UNPACKED_BYTES {
            return Err(UnpackError::Invalid);
        }
        std::fs::write(dir.join(name), bytes)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub(crate) fn config(index: &str) -> String {
        format!(
            r#"{{"version":1,"cell":72,"columns":16,"rows":16,"sheets":2,"unicode":"17.0","index":{{{index}}}}}"#
        )
    }

    pub(crate) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, bytes) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        out.into_inner()
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("quill-emoji-pack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn parses_and_looks_up_with_or_without_fe0f() {
        let pack = SpritePack::parse(
            config(r#""😀":[0,0],"❤":[0,5],"👍🏽":[1,3],"👨‍👩‍👧":[1,4],"🇺🇸":[1,255]"#).as_bytes(),
        )
        .unwrap();
        assert_eq!(pack.len(), 5);
        assert_eq!(pack.lookup("😀"), Some(Cell { sheet: 0, index: 0 }));
        assert_eq!(pack.lookup("❤\u{fe0f}"), Some(Cell { sheet: 0, index: 5 }));
        assert_eq!(pack.lookup("❤"), Some(Cell { sheet: 0, index: 5 }));
        assert_eq!(pack.lookup("👍🏽"), Some(Cell { sheet: 1, index: 3 }));
        assert_eq!(pack.lookup("👨‍👩‍👧"), Some(Cell { sheet: 1, index: 4 }));
        assert_eq!(pack.lookup("🙂"), None);
        assert_eq!(pack.cell_origin(17), (72, 72));
    }

    #[test]
    fn rejects_other_versions_and_drops_cells_out_of_range() {
        assert!(
            SpritePack::parse(
                config("")
                    .replace("\"version\":1", "\"version\":2")
                    .as_bytes()
            )
            .is_none()
        );
        assert!(SpritePack::parse(b"not json").is_none());
        let pack =
            SpritePack::parse(config(r#""😀":[2,0],"😁":[0,256],"😂":[0,1]"#).as_bytes()).unwrap();
        assert_eq!(pack.len(), 1);
    }

    #[test]
    fn part_names_are_vetted() {
        assert!(good_part_name("config.json"));
        assert!(good_part_name("emoji_0.webp"));
        assert!(good_part_name("emoji_15.webp"));
        assert!(!good_part_name("../emoji_0.webp"));
        assert!(!good_part_name("emoji_/../x.webp"));
        assert!(!good_part_name("sub/config.json"));
        assert!(!good_part_name("emoji_.webp"));
        assert!(!good_part_name("evil.sh"));
    }

    #[test]
    fn unpack_installs_a_complete_pack_and_skips_traversal() {
        let dir = temp("ok").join("noto");
        let cfg = config(r#""😀":[0,0]"#);
        let zip = zip_of(&[
            ("config.json", cfg.as_bytes()),
            ("emoji_0.webp", b"x"),
            ("emoji_1.webp", b"y"),
            ("../escape.txt", b"z"),
        ]);
        unpack(&zip, &dir).unwrap();
        // Installing again replaces the pack in place.
        unpack(&zip, &dir).unwrap();
        assert!(is_ready(&dir));
        assert!(!dir.parent().unwrap().join("escape.txt").exists());
        let left: Vec<_> = std::fs::read_dir(dir.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["noto"]);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn unpack_refuses_an_incomplete_pack_and_keeps_the_old_one() {
        let dir = temp("partial").join("noto");
        let cfg = config(r#""😀":[0,0]"#);
        let full = zip_of(&[
            ("config.json", cfg.as_bytes()),
            ("emoji_0.webp", b"x"),
            ("emoji_1.webp", b"y"),
        ]);
        unpack(&full, &dir).unwrap();
        let partial = zip_of(&[("config.json", cfg.as_bytes()), ("emoji_0.webp", b"x")]);
        assert!(matches!(unpack(&partial, &dir), Err(UnpackError::Invalid)));
        assert!(matches!(
            unpack(b"garbage", &dir),
            Err(UnpackError::Invalid)
        ));
        assert!(is_ready(&dir));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn overlapping_installs_of_one_set_both_land() {
        let dir = temp("overlap").join("noto");
        let cfg = config(r#""😀":[0,0]"#);
        let zip = zip_of(&[
            ("config.json", cfg.as_bytes()),
            ("emoji_0.webp", b"x"),
            ("emoji_1.webp", b"y"),
        ]);
        let results: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| unpack(&zip, &dir).is_ok()))
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap_or(false))
                .collect()
        });
        assert!(results.iter().all(|ok| *ok));
        assert!(is_ready(&dir));
        let left = std::fs::read_dir(dir.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    pub(crate) fn sample_webp() -> Vec<u8> {
        #[cfg(feature = "ui")]
        {
            let sheet = image::RgbaImage::from_pixel(32, 16, image::Rgba([255, 0, 0, 255]));
            let mut bytes = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
                .encode(&sheet, 32, 16, image::ExtendedColorType::Rgba8)
                .unwrap();
            bytes
        }
        #[cfg(not(feature = "ui"))]
        {
            b"RIFF\x12\x00\x00\x00WEBPVP8L\x06\x00\x00\x00\x2f\x00\x00\x00\x00\x00".to_vec()
        }
    }

    #[test]
    fn pack_name_is_sanitized_and_bounded() {
        let cfg = r#"{"version":1,"name":"  My\n\tEmoji Pack  ","cell":72,"columns":16,"rows":16,"sheets":1,"index":{"😀":[0,0]}}"#;
        let pack = SpritePack::parse(cfg.as_bytes()).unwrap();
        assert_eq!(pack.name.as_deref(), Some("MyEmoji Pack"));

        let blank = r#"{"version":1,"name":"   \n  ","cell":72,"columns":16,"rows":16,"sheets":1,"index":{"😀":[0,0]}}"#;
        assert_eq!(SpritePack::parse(blank.as_bytes()).unwrap().name, None);

        let long = format!(
            r#"{{"version":1,"name":"{}","cell":72,"columns":16,"rows":16,"sheets":1,"index":{{"😀":[0,0]}}}}"#,
            "a".repeat(80)
        );
        let parsed = SpritePack::parse(long.as_bytes()).unwrap();
        assert_eq!(
            parsed.name.as_deref().map(str::len),
            Some(MAX_PACK_NAME_CHARS)
        );
    }

    #[test]
    fn custom_unpack_supports_single_root_folder_and_validates_sheets() {
        let dir = temp("custom-folder").join("custom");
        let cfg = r#"{"version":1,"name":"Folder Pack","cell":16,"columns":2,"rows":1,"sheets":1,"index":{"😀":[0,0]}}"#;
        let webp = sample_webp();
        let zip = zip_of(&[
            ("my-pack/config.json", cfg.as_bytes()),
            ("my-pack/emoji_0.webp", &webp),
            ("__MACOSX/my-pack/._config.json", b"junk"),
            ("my-pack/../escape.txt", b"no"),
        ]);
        unpack_custom(&zip, &dir).unwrap();
        let pack = SpritePack::load(&dir).unwrap();
        assert_eq!(pack.name.as_deref(), Some("Folder Pack"));
        assert_eq!(pack.lookup("😀"), Some(Cell { sheet: 0, index: 0 }));
        assert!(!dir.parent().unwrap().join("escape.txt").exists());

        // Non-WebP sheet is rejected without clobbering the installed pack.
        let bad_sheet = zip_of(&[
            ("config.json", cfg.as_bytes()),
            ("emoji_0.webp", b"not a webp"),
        ]);
        assert!(matches!(
            unpack_custom(&bad_sheet, &dir),
            Err(UnpackError::Invalid)
        ));

        // Empty emoji index is rejected without clobbering the installed pack.
        let empty_index = zip_of(&[
            (
                "config.json",
                br#"{"version":1,"cell":16,"columns":2,"rows":1,"sheets":1,"index":{}}"#,
            ),
            ("emoji_0.webp", &webp),
        ]);
        assert!(matches!(
            unpack_custom(&empty_index, &dir),
            Err(UnpackError::Invalid)
        ));
        assert!(is_ready(&dir));

        remove(&dir).unwrap();
        assert!(!dir.exists());
        // Removing again when absent succeeds cleanly.
        remove(&dir).unwrap();
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
