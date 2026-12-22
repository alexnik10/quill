//! JPEG XL, HEIC and AVIF files cut short (an interrupted download, a half
//! written file): each must be refused as damaged, or decode to exactly the
//! pixels of the whole file. Never a blank or partly blank picture.

use super::complete::{cut_short, file_cut_short};
use super::{DecodeError, DecodeSize, Sniffed, decode_image, sniff};
use std::path::Path;

pub(super) fn cut_fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/images/cut")
        .join(name);
    std::fs::read(path).unwrap()
}

/// The lengths each file is cut to: fractions of it, and a few bytes short.
fn cuts(len: usize) -> Vec<usize> {
    let mut cuts = vec![len / 4, len / 2, len * 3 / 4, len * 95 / 100];
    cuts.extend([64, 16, 4, 1].map(|short| len - short));
    cuts
}

/// Every cut of `name` that opened as something other than the whole file.
fn wrong_cuts(name: &str) -> Vec<String> {
    let bytes = cut_fixture(name);
    let decode = |bytes: &[u8]| decode_image(bytes, None, DecodeSize::FULL);
    let whole = match decode(&bytes) {
        Ok(image) => Some(image),
        // Only macOS promises to read all of these: elsewhere it is up to
        // the system's codecs (a libheif may fail on the tiled picture).
        Err(err) if cfg!(target_os = "macos") => panic!("{name}: whole file: {err}"),
        Err(_) => None,
    };
    cuts(bytes.len())
        .into_iter()
        .filter_map(|len| match decode(&bytes[..len]) {
            Err(DecodeError::Failed(_)) => None,
            Ok(image) if Some(&image) == whole.as_ref() => None,
            Ok(image) => Some(format!(
                "{name} cut to {len}/{}: opened {:?} with other pixels",
                bytes.len(),
                image.dimensions()
            )),
            Err(other) => Some(format!("{name} cut to {len}/{}: {other}", bytes.len())),
        })
        .collect()
}

fn assert_refused(names: &[&str]) {
    let wrong: Vec<String> = names.iter().flat_map(|name| wrong_cuts(name)).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_cut_jpeg_xl_is_refused() {
    assert_refused(&[
        "opaque.jxl",
        "alpha.jxl",
        "rot.jxl",
        "anim.jxl",
        "progressive.jxl",
        "boxed.jxl",
        "icc.jxl",
    ]);
}

/// Linux reads whole ones through libheif, which not every system has, and
/// Windows through codecs from the Store: the cut ones need neither.
#[test]
fn a_cut_heic_or_avif_is_refused() {
    assert_refused(&[
        "opaque.heic",
        "alpha.heic",
        "rot.heic",
        "opaque.avif",
        "alpha.avif",
        "rot.avif",
        "anim.avif",
        // Written by Apple's own encoder (macOS 15): a tiled picture as a
        // phone saves it, an animation, a rotation and an alpha plane.
        "grid.heic",
        "sequence.heics",
        "apple-rot.heic",
        "apple-alpha.heic",
    ]);
}

/// Every complete fixture passes the check, with or without a vendor's
/// trailer after the picture.
#[test]
fn whole_files_are_not_taken_for_cut_ones() {
    for name in [
        "opaque.heic",
        "alpha.heic",
        "rot.heic",
        "grid.heic",
        "sequence.heics",
        "apple-rot.heic",
        "apple-alpha.heic",
        "opaque.avif",
        "alpha.avif",
        "rot.avif",
        "anim.avif",
        "opaque.jxl",
        "alpha.jxl",
        "rot.jxl",
        "anim.jxl",
        "progressive.jxl",
        "boxed.jxl",
        "icc.jxl",
    ] {
        let mut bytes = cut_fixture(name);
        let sniffed = sniff(&bytes, None);
        assert!(!cut_short(&bytes, sniffed), "{name}");
        // A trailer some cameras append after the picture.
        bytes.extend_from_slice(b"SEFHk\0\0\0\x12\x34trailing bytes SEFT");
        assert!(!cut_short(&bytes, sniffed), "{name} with a trailer");
    }
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).unwrap();
    [&size.to_be_bytes(), kind.as_slice(), body].concat()
}

/// A HEIF file whose one item is `length` bytes at `offset`, with `mdat`
/// after its description.
fn heif(offset: u32, length: u32, mdat: &[u8]) -> Vec<u8> {
    let mut iloc = vec![0, 0, 0, 0, 0x44, 0, 0, 1, 0, 1, 0, 0, 0, 1];
    iloc.extend_from_slice(&offset.to_be_bytes());
    iloc.extend_from_slice(&length.to_be_bytes());
    let meta = [vec![0; 4], boxed(b"iloc", &iloc)].concat();
    let ftyp = boxed(b"ftyp", b"heic\0\0\0\0");
    [ftyp, boxed(b"meta", &meta), mdat.to_vec()].concat()
}

#[test]
fn an_item_past_the_end_is_a_cut_file() {
    let data_at = u32::try_from(heif(0, 0, &[]).len()).unwrap() + 8;
    let whole = heif(data_at, 4, &boxed(b"mdat", b"data"));
    assert!(!cut_short(&whole, Sniffed::Heif));
    // Cut exactly between the description and the data.
    assert!(cut_short(&heif(data_at, 4, &[]), Sniffed::Heif));
    // An `mdat` that runs to the end of the file has no size to check.
    let open_ended = |data: &[u8]| [&[0, 0, 0, 0], b"mdat".as_slice(), data].concat();
    assert!(!cut_short(
        &heif(data_at, 4, &open_ended(b"data")),
        Sniffed::Heif
    ));
    assert!(cut_short(
        &heif(data_at, 4, &open_ended(b"da")),
        Sniffed::Heif
    ));
    // Nothing that describes a picture at all.
    assert!(cut_short(&boxed(b"ftyp", b"heic\0\0\0\0"), Sniffed::Heif));
}

/// The check the HDR viewer makes from a path, on its own fixtures.
#[test]
fn a_cut_hdr_fixture_is_seen_from_its_path() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hdr");
    let dir = quill::scratch::process_dir("quill-cut-hdr-paths");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["pq.heic", "pq.jxl", "gainmap.heic", "sdr.heic"] {
        assert!(!file_cut_short(&fixtures.join(name)), "{name}: whole");
        let bytes = std::fs::read(fixtures.join(name)).unwrap();
        for len in cuts(bytes.len()) {
            let path = dir.join(format!("{len}-{name}"));
            std::fs::write(&path, &bytes[..len]).unwrap();
            assert!(file_cut_short(&path), "{name} cut to {len}");
        }
    }
    // Not a regular file, not there, and another format.
    assert!(!file_cut_short(&dir));
    assert!(!file_cut_short(&dir.join("missing.heic")));
    assert!(!file_cut_short(&fixtures.join("ultrahdr.jpg")));
}

/// Bytes after `ftyp` that are not boxes the check can follow say nothing
/// about where the file ends: the decoder judges those.
#[test]
fn a_layout_without_meta_is_cut_only_when_the_file_ran_out() {
    let ftyp = boxed(b"ftyp", b"heic\0\0\0\0");
    let after = |tail: &[u8]| cut_short(&[ftyp.as_slice(), tail].concat(), Sniffed::Heif);
    // A size smaller than the box's own header.
    assert!(!after(b"\0\0\0\x04junk and more"), "not a box");
    // A kind nobody defines, longer than the file.
    assert!(!after(b"\0\0\x10\0abcdefgh"), "unknown box past the end");
    // The file ends between boxes, or inside the next one's header.
    assert!(after(b""), "nothing after ftyp");
    assert!(after(b"\0\0\x10"), "part of a size");
    assert!(after(b"\0\0\0\x01mdat\0\0\0\0"), "part of a long size");
    // Inside padding or a vendor box that may stand before `meta`.
    for kind in [b"free", b"skip", b"uuid"] {
        let cut = [&[0, 0, 0x10, 0], kind.as_slice(), b"data"].concat();
        assert!(after(&cut), "{kind:?} past the end");
    }
}

/// AVIF's `mini` box holds the whole picture without a `meta`.
#[test]
fn a_mini_box_file_is_left_to_the_decoder() {
    let ftyp = boxed(b"ftyp", b"mif3\0\0\0\0mif3avif");
    let whole = [ftyp, boxed(b"mini", &[0; 32])].concat();
    assert_eq!(sniff(&whole, None), Sniffed::Avif);
    assert!(!cut_short(&whole, Sniffed::Avif));
    assert!(cut_short(&whole[..whole.len() - 1], Sniffed::Avif));
}
