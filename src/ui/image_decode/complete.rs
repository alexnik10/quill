//! Whether a JPEG XL, HEIC or AVIF file ends before the picture does.
//!
//! The system decoder cannot be asked. For a cut file ImageIO (macOS 15)
//! reports `kCGImageStatusComplete` for the file and for every frame, and
//! hands back a fully transparent picture, so the bytes are checked before
//! any decoder sees them.
//!
//! Only positive evidence of missing bytes counts: a layout these checks
//! cannot follow is left for the decoder to judge.

use super::Sniffed;

/// [`cut_short`] for a file something other than `decode_image` is about to
/// hand to a decoder. Reads all of a JPEG XL, HEIC or AVIF file and the
/// first bytes of any other; never a FIFO or a file over
/// [`READ_BYTES_LIMIT`]. A file that cannot be read is not called cut.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn file_cut_short(path: &std::path::Path) -> bool {
    use super::{READ_BYTES_LIMIT, sniff};
    use std::io::Read;
    // Enough of a file to tell its format (`ftyp` and its brands).
    const HEAD_BYTES: u64 = 512;
    let read = || -> Option<bool> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > READ_BYTES_LIMIT as u64 {
            return None;
        }
        let mut file = std::fs::File::open(path).ok()?;
        let mut bytes = Vec::new();
        file.by_ref()
            .take(HEAD_BYTES)
            .read_to_end(&mut bytes)
            .ok()?;
        let sniffed = sniff(&bytes, Some(path));
        if !matches!(sniffed, Sniffed::Heif | Sniffed::Avif | Sniffed::JpegXl) {
            return Some(false);
        }
        file.read_to_end(&mut bytes).ok()?;
        Some(cut_short(&bytes, sniffed))
    };
    read() == Some(true)
}

pub(super) fn cut_short(bytes: &[u8], sniffed: Sniffed) -> bool {
    match sniffed {
        Sniffed::Heif | Sniffed::Avif => heif_cut_short(bytes),
        Sniffed::JpegXl => jxl_cut_short(bytes),
        Sniffed::Raster(_) | Sniffed::Svg | Sniffed::Other => false,
    }
}

/// A JPEG XL codestream says where its last frame ends; jxl-oxide reads that
/// far without rendering anything.
///
/// The file is fed in one piece and the header initialised once.
/// `JxlImageBuilder::read` feeds 4 KB at a time and parses the header and the
/// whole ICC profile again after each piece, which a large profile turns into
/// minutes.
#[cfg(not(target_arch = "wasm32"))]
fn jxl_cut_short(bytes: &[u8]) -> bool {
    super::contained(|| {
        let mut image = jxl_oxide::JxlImage::builder()
            .alloc_tracker(jxl_oxide::AllocTracker::with_limit(
                super::rust_codecs::JXL_MEMORY_LIMIT,
            ))
            .build_uninit();
        // An error from here on is a file jxl-oxide cannot follow.
        if image
            .feed_bytes(&super::jxl_boxes::picture_only(bytes))
            .is_err()
        {
            return Ok(false);
        }
        Ok(match image.try_init() {
            // Not `finalize` first: it fails for a file cut inside a `brob`
            // or `jbrd` box, which may stand before the picture's last piece.
            Ok(jxl_oxide::InitializeResult::Initialized(image)) => !image.is_loading_done(),
            // The file ends inside the image header.
            Ok(jxl_oxide::InitializeResult::NeedMoreData(_)) => true,
            Err(_) => false,
        })
    })
    .unwrap_or(false)
}

#[cfg(target_arch = "wasm32")]
fn jxl_cut_short(_bytes: &[u8]) -> bool {
    false
}

/// One box of an ISO base media file.
struct IsoBox<'a> {
    kind: [u8; 4],
    /// `None` when the box says it is longer than what is left of the file.
    body: Option<&'a [u8]>,
    rest: &'a [u8],
}

/// The box `bytes` starts with. `None` when they do not start with one.
fn iso_box(bytes: &[u8]) -> Option<IsoBox<'_>> {
    let mut read = bytes;
    let short = u32::try_from(uint(&mut read, 4)?).ok()?;
    let kind: [u8; 4] = read.split_off(..4)?.try_into().ok()?;
    let size = match short {
        // Runs to the end of the file.
        0 => bytes.len() as u64,
        1 => uint(&mut read, 8)?,
        size => u64::from(size),
    };
    let header = bytes.len() - read.len();
    let size = usize::try_from(size).unwrap_or(usize::MAX);
    if size < header {
        return None;
    }
    Some(IsoBox {
        kind,
        body: bytes.get(header..size),
        rest: bytes.get(size..).unwrap_or_default(),
    })
}

/// A HEIF / AVIF file is cut when a box holding the picture or its
/// description is incomplete, when an item's data lies past the end, or when
/// the file ran out before any description (`meta`, `moov`, or AVIF's `mini`).
/// Other bytes after those (a vendor's trailer) do not matter.
///
/// A box longer than what is left counts as the file running out only for the
/// kinds named here. Any other kind may not be a box at all (a trailer, or a
/// layout this cannot follow), so the decoder judges it.
fn heif_cut_short(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    let mut meta = None;
    // A description other than `meta`.
    let mut other = false;
    let ran_out = loop {
        let Some(next) = iso_box(rest) else {
            // Nothing left, or not even a whole box header. Otherwise these
            // bytes are not a box.
            break rest.len() < 8 || (rest.len() < 16 && rest.starts_with(&[0, 0, 0, 1]));
        };
        let Some(body) = next.body else {
            if matches!(
                &next.kind,
                b"ftyp" | b"meta" | b"moov" | b"moof" | b"mdat" | b"mini"
            ) {
                return true;
            }
            // Padding and vendor boxes may stand before `meta`.
            break matches!(&next.kind, b"free" | b"skip" | b"uuid");
        };
        match &next.kind {
            b"meta" => meta = Some(body),
            b"moov" | b"mini" => other = true,
            _ => {}
        }
        rest = next.rest;
    };
    match meta {
        Some(meta) => items_past_end(meta, bytes.len() as u64) == Some(true),
        None => ran_out && !other,
    }
}

/// Whether the item locations (`iloc`) in a `meta` box point past `len`.
/// `None` when there is no table this can read.
fn items_past_end(meta: &[u8], len: u64) -> Option<bool> {
    // `meta` is a full box: version and flags come before its children.
    let mut children = meta.get(4..)?;
    let mut table = loop {
        let next = iso_box(children)?;
        if &next.kind == b"iloc" {
            break next.body?;
        }
        children = next.rest;
    };
    let version = uint(&mut table, 1)?;
    uint(&mut table, 3)?;
    let sizes = uint(&mut table, 2)?;
    let width = |shift: u32| ((sizes >> shift) & 0xF) as usize;
    let (offset_size, length_size) = (width(12), width(8));
    let (base_size, index_size) = (width(4), if version == 0 { 0 } else { width(0) });
    let id_size = if version < 2 { 2 } else { 4 };
    // Extents of no bytes would make a damaged count cost nothing to loop on.
    if offset_size + length_size + index_size == 0 {
        return None;
    }
    for _ in 0..uint(&mut table, id_size)? {
        uint(&mut table, id_size)?;
        let method = if version == 0 {
            0
        } else {
            uint(&mut table, 2)? & 0xF
        };
        let data_reference = uint(&mut table, 2)?;
        let base = uint(&mut table, base_size)?;
        for _ in 0..uint(&mut table, 2)? {
            uint(&mut table, index_size)?;
            let offset = uint(&mut table, offset_size)?;
            let length = uint(&mut table, length_size)?;
            // Only offsets into this file (not into `idat` or another file).
            let end = base.saturating_add(offset).saturating_add(length);
            if method == 0 && data_reference == 0 && end > len {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// Take a big-endian number of `size` bytes (at most 8) off the front.
fn uint(bytes: &mut &[u8], size: usize) -> Option<u64> {
    if size > 8 {
        return None;
    }
    let taken = bytes.split_off(..size)?;
    Some(
        taken
            .iter()
            .fold(0, |value, &byte| (value << 8) | u64::from(byte)),
    )
}
