//! When the system decoder (ImageIO, WIC) may stand in for ours: only for a
//! kind of file ours does not read, never for a damaged one.

use super::{DecodeError, DecodeSize, contained, rust_codecs, rust_then_system};
use image::{ImageFormat, RgbaImage};
use std::cell::Cell;
use std::io::Cursor;
use std::path::Path;

/// `rust` through the chooser with a system decoder that "reads" anything:
/// the outcome, and whether it was asked.
fn choose(rust: Result<RgbaImage, DecodeError>) -> (Result<(u32, u32), DecodeError>, bool) {
    let asked = Cell::new(false);
    let result = rust_then_system(rust, || {
        asked.set(true);
        Ok(RgbaImage::new(3, 5))
    });
    (result.map(|image| image.dimensions()), asked.get())
}

#[test]
fn only_an_unsupported_kind_reaches_the_system_decoder() {
    assert_eq!(choose(Ok(RgbaImage::new(2, 2))), (Ok((2, 2)), false));
    assert_eq!(choose(Err(DecodeError::Unsupported)), (Ok((3, 5)), true));
    let failed = DecodeError::Failed("cut short".into());
    assert_eq!(choose(Err(failed.clone())), (Err(failed), false));
    assert_eq!(
        choose(Err(DecodeError::TooLarge)),
        (Err(DecodeError::TooLarge), false)
    );
    let panicked = contained(|| panic!("decoder bug"));
    assert_eq!(
        choose(panicked),
        (Err(DecodeError::Failed("decoder panicked".into())), false)
    );
}

#[test]
fn a_system_decoder_that_also_fails_leaves_unsupported() {
    for system in [DecodeError::TooLarge, DecodeError::Failed("no".into())] {
        let result = rust_then_system(Err(DecodeError::Unsupported), || Err(system));
        assert_eq!(result.err(), Some(DecodeError::Unsupported));
    }
    let result = rust_then_system(Err(DecodeError::Unsupported), || panic!("codec bug"));
    assert_eq!(result.err(), Some(DecodeError::Unsupported));
}

/// A little-endian TIFF of 2x1 pixels with one byte per sample: one strip,
/// or one strip per channel when `planar`.
fn tiff(compression: u32, photometric: u32, channels: u32, bits: u16, planar: bool) -> Vec<u8> {
    const ENTRIES: u32 = 10;
    let extra_at = 8 + 2 + ENTRIES * 12 + 4;
    let strips = if planar { channels } else { 1 };
    let strip_len = if planar { 2 } else { 2 * channels };
    // After the directory: bits per sample, strip offsets, strip lengths.
    let (bits_at, offsets_at) = (extra_at, extra_at + channels * 2);
    let lengths_at = offsets_at + strips * 4;
    let data_at = lengths_at + strips * 4;
    let array = |at: u32, only: u32| if strips == 1 { only } else { at };
    let bits_field = if channels == 1 {
        u32::from(bits)
    } else {
        bits_at
    };
    let entries: [(u16, u16, u32, u32); ENTRIES as usize] = [
        (256, 3, 1, 2),
        (257, 3, 1, 1),
        (258, 3, channels, bits_field),
        (259, 3, 1, compression),
        (262, 3, 1, photometric),
        (273, 4, strips, array(offsets_at, data_at)),
        (277, 3, 1, channels),
        (278, 3, 1, 1),
        (279, 4, strips, array(lengths_at, strip_len)),
        (284, 3, 1, if planar { 2 } else { 1 }),
    ];
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend_from_slice(&(ENTRIES as u16).to_le_bytes());
    for (tag, kind, count, value) in entries {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[0; 4]);
    for _ in 0..channels {
        out.extend_from_slice(&bits.to_le_bytes());
    }
    for strip in 0..strips {
        out.extend_from_slice(&(data_at + strip * strip_len).to_le_bytes());
    }
    for _ in 0..strips {
        out.extend_from_slice(&strip_len.to_le_bytes());
    }
    out.resize((data_at + strips * strip_len) as usize, 0);
    out
}

fn raster(bytes: &[u8], format: ImageFormat) -> Result<(u32, u32), DecodeError> {
    rust_codecs::decode_raster(bytes, format, DecodeSize::FULL).map(|image| image.dimensions())
}

/// Each of these must keep reaching ImageIO / WIC. The first is refused when
/// the decoder is made, the rest only once it reads the pixels.
#[test]
fn tiff_kinds_we_cannot_read_are_unsupported() {
    let whole = tiff(1, 2, 3, 8, false);
    assert_eq!(raster(&whole, ImageFormat::Tiff), Ok((2, 1)), "the builder");
    for (name, bytes) in [
        ("12-bit gray", tiff(1, 1, 1, 12, false)),
        ("planar CMYK", tiff(1, 5, 4, 8, true)),
        ("ZSTD", tiff(50_000, 2, 3, 8, false)),
        ("WebP in TIFF", tiff(50_001, 2, 3, 8, false)),
        ("LZMA", tiff(34_925, 2, 3, 8, false)),
    ] {
        assert_eq!(
            raster(&bytes, ImageFormat::Tiff),
            Err(DecodeError::Unsupported),
            "{name}"
        );
    }
}

#[test]
fn jpeg_codings_we_cannot_read_are_unsupported() {
    let mut jpeg = Vec::new();
    image::RgbImage::new(16, 8)
        .write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
        .unwrap();
    let frame = jpeg.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    // Lossless, differential and the arithmetic codings.
    for marker in [0xC3, 0xC5, 0xC9, 0xCA, 0xCB, 0xCF] {
        let mut other = jpeg.clone();
        other[frame + 1] = marker;
        assert_eq!(
            raster(&other, ImageFormat::Jpeg),
            Err(DecodeError::Unsupported),
            "SOF marker {marker:#X}"
        );
    }
    let mut deep = jpeg.clone();
    deep[frame + 4] = 12;
    assert_eq!(
        raster(&deep, ImageFormat::Jpeg),
        Err(DecodeError::Unsupported),
        "12-bit"
    );
}

/// ImageIO was once needed for these; ours reads them, so a damaged one is
/// refused like any other.
#[test]
fn a_cmyk_jpeg_is_ours() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/images/halves-cmyk.jpg");
    let bytes = std::fs::read(path).unwrap();
    let image =
        rust_codecs::decode_raster(&bytes, ImageFormat::Jpeg, DecodeSize::FULL).expect("CMYK JPEG");
    assert_eq!(image.dimensions(), (32, 16));
    let (left, right) = (image.get_pixel(4, 8).0, image.get_pixel(27, 8).0);
    assert!(left[0] > 200 && left[2] < 60, "{left:?}");
    assert!(right[2] > 200 && right[0] < 60, "{right:?}");
    assert!(matches!(
        raster(&bytes[..bytes.len() / 3], ImageFormat::Jpeg),
        Err(DecodeError::Failed(_))
    ));
}
