//! The Windows clipboard's `CF_DIB` as a BMP file
//! (`third_party/gpui-platform-windows/src/dib.rs`, which builds anywhere).

#[allow(unreachable_pub, clippy::indexing_slicing)]
#[path = "../../../third_party/gpui-platform-windows/src/dib.rs"]
mod dib;

const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
const RED: u32 = 0x00FF_0000;
const GREEN: u32 = 0x0000_FF00;
const BLUE: u32 = 0x0000_00FF;
const ALPHA: u32 = 0xFF00_0000;

/// The colors of a 3x2 picture, top row first, all different so that a
/// shift of even one pixel shows.
const PIXELS: [[[u8; 3]; 3]; 2] = [
    [[200, 10, 20], [30, 190, 40], [50, 60, 180]],
    [[170, 160, 10], [10, 150, 140], [130, 20, 120]],
];

/// A DIB of `PIXELS` with a header of `header` bytes (40, 108 or 124).
fn dib(header: u32, bits: u16, compression: u32, top_down: bool) -> Vec<u8> {
    let height: i32 = if top_down { -2 } else { 2 };
    let mut out = Vec::new();
    out.extend_from_slice(&header.to_le_bytes());
    out.extend_from_slice(&3_i32.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(&compression.to_le_bytes());
    out.resize(40, 0);
    if header > 40 {
        for mask in [RED, GREEN, BLUE, ALPHA] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        out.resize(header as usize, 0);
    } else if compression == BI_BITFIELDS {
        for mask in [RED, GREEN, BLUE] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
    }
    let mut rows: Vec<_> = PIXELS.iter().collect();
    if !top_down {
        rows.reverse();
    }
    for row in rows {
        let start = out.len();
        for [r, g, b] in row {
            out.extend_from_slice(&[*b, *g, *r]);
            if bits == 32 {
                out.push(255);
            }
        }
        while (out.len() - start) % 4 != 0 {
            out.push(0);
        }
    }
    out
}

fn decoded(dib: &[u8]) -> Vec<[u8; 3]> {
    let bmp = dib::convert_dib_to_bmp(dib).expect("a BMP");
    let picture = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
        .expect("decodes")
        .to_rgb8();
    assert_eq!(picture.dimensions(), (3, 2));
    picture.pixels().map(|pixel| pixel.0).collect()
}

#[test]
fn every_usual_dib_becomes_the_same_picture() {
    let wanted: Vec<[u8; 3]> = PIXELS.concat();
    let mut wrong = Vec::new();
    for (header, bits, compression) in [
        (40, 24, BI_RGB),
        (40, 32, BI_RGB),
        (40, 32, BI_BITFIELDS),
        (108, 24, BI_RGB),
        (108, 32, BI_BITFIELDS),
        (124, 32, BI_RGB),
        (124, 32, BI_BITFIELDS),
    ] {
        for top_down in [false, true] {
            if decoded(&dib(header, bits, compression, top_down)) != wanted {
                wrong.push((header, bits, compression, top_down));
            }
        }
    }
    assert_eq!(wrong, [], "(header, bits, compression, top down)");
}

#[test]
fn a_header_cut_short_is_refused() {
    assert_eq!(dib::convert_dib_to_bmp(&[0; 39]), None);
}

/// Microsoft also documents the masks written again after a V4 or V5 header.
#[test]
fn masks_after_a_v4_or_v5_header_are_skipped() {
    let wanted: Vec<[u8; 3]> = PIXELS.concat();
    for header in [108, 124] {
        for top_down in [false, true] {
            let mut bytes = dib(header, 32, BI_BITFIELDS, top_down);
            let masks: Vec<u8> = bytes[40..52].to_vec();
            let at = header as usize;
            bytes.splice(at..at, masks);
            assert_eq!(decoded(&bytes), wanted, "{header} {top_down}");
        }
    }
}

fn pixel_offset(bytes: &[u8]) -> Option<u32> {
    let bmp = dib::convert_dib_to_bmp(bytes)?;
    Some(u32::from_le_bytes(bmp[10..14].try_into().expect("offset")))
}

/// A 3x2 picture's header of 40 bytes with `tail` after it.
fn bare(header: u32, bits: u16, compression: u32, colors: u32, tail: usize) -> Vec<u8> {
    let mut out = dib(header, bits, BI_RGB, false);
    out.truncate(header as usize);
    out[16..20].copy_from_slice(&compression.to_le_bytes());
    out[32..36].copy_from_slice(&colors.to_le_bytes());
    out.resize(header as usize + tail, 0);
    out
}

#[test]
fn sixteen_bit_palettes_and_alpha_masks() {
    // 16 bit, 5-6-5: masks after a 40-byte header, pixels in two rows of 8.
    let mut bytes = bare(40, 16, BI_BITFIELDS, 0, 0);
    for mask in [0xF800_u32, 0x07E0, 0x001F] {
        bytes.extend_from_slice(&mask.to_le_bytes());
    }
    for pixel in [0xF800_u16, 0x07E0, 0x001F, 0, 0x001F, 0x07E0, 0xF800, 0] {
        bytes.extend_from_slice(&pixel.to_le_bytes());
    }
    assert_eq!(pixel_offset(&bytes), Some(14 + 40 + 12));
    let blue_green_red = [[0, 0, 255], [0, 255, 0], [255, 0, 0]];
    let red_green_blue = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    assert_eq!(decoded(&bytes), [blue_green_red, red_green_blue].concat());
    // 8 bit with a palette of two colors, and one with every value.
    let mut bytes = bare(40, 8, BI_RGB, 2, 0);
    bytes.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
    bytes.extend_from_slice(&[0, 1, 0, 0, 1, 0, 1, 0]);
    assert_eq!(pixel_offset(&bytes), Some(14 + 40 + 8));
    let (red, green) = ([255, 0, 0], [0, 255, 0]);
    assert_eq!(decoded(&bytes), [green, red, green, red, green, red]);
    assert_eq!(
        pixel_offset(&bare(40, 8, BI_RGB, 0, 1032)),
        Some(14 + 40 + 1024)
    );
    // A palette of a deeper picture is skipped too.
    assert_eq!(
        pixel_offset(&bare(40, 24, BI_RGB, 3, 36)),
        Some(14 + 40 + 12)
    );
    assert_eq!(pixel_offset(&bare(40, 32, 6, 0, 40)), Some(14 + 40 + 16));
}

#[test]
fn a_header_under_forty_bytes_is_refused() {
    let mut bytes = dib(40, 32, BI_RGB, false);
    bytes[0..4].copy_from_slice(&12_u32.to_le_bytes());
    assert_eq!(dib::convert_dib_to_bmp(&bytes), None);
}

/// `dib` with `alpha` in the fourth byte of every pixel.
fn with_alpha(header: u32, compression: u32, alpha: [u8; 6]) -> Vec<u8> {
    let mut bytes = dib(header, 32, compression, false);
    let pixels = bytes.len() - 24;
    for (pixel, value) in alpha.into_iter().enumerate() {
        if let Some(byte) = bytes.get_mut(pixels + pixel * 4 + 3) {
            *byte = value;
        }
    }
    bytes
}

fn rgba(bytes: &[u8]) -> Vec<[u8; 4]> {
    let bmp = dib::convert_dib_to_bmp(bytes).expect("a BMP");
    image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
        .expect("decodes")
        .to_rgba8()
        .pixels()
        .map(|pixel| pixel.0)
        .collect()
}

const HEADERS: [(u32, u32); 6] = [
    (40, BI_RGB),
    (40, BI_BITFIELDS),
    (108, BI_RGB),
    (108, BI_BITFIELDS),
    (124, BI_RGB),
    (124, BI_BITFIELDS),
];

/// Many programs write 0 in every alpha byte and mean an opaque picture.
#[test]
fn a_bitmap_with_no_alpha_anywhere_is_opaque() {
    for (header, compression) in HEADERS {
        let decoded = rgba(&with_alpha(header, compression, [0; 6]));
        assert!(
            decoded.iter().all(|pixel| pixel[3] == 255),
            "{header} {compression}: {decoded:?}"
        );
        let colors: Vec<[u8; 3]> = decoded.iter().map(|p| [p[0], p[1], p[2]]).collect();
        assert_eq!(colors, PIXELS.concat(), "{header} {compression}");
    }
}

/// Where the header names an alpha mask, real transparency stays.
#[test]
fn real_transparency_is_kept() {
    let alpha = [255, 0, 128, 255, 0, 64];
    for header in [108, 124] {
        {
            let compression = BI_BITFIELDS;
            let decoded = rgba(&with_alpha(header, compression, alpha));
            let kept: Vec<u8> = decoded.iter().map(|pixel| pixel[3]).collect();
            // Rows are stored bottom up.
            assert_eq!(kept, [255, 0, 64, 255, 0, 128], "{header} {compression}");
        }
    }
}

#[test]
fn png_wins_over_a_bitmap_and_over_nothing_else() {
    let (dib_format, png, gif) = (8, 49_300, 49_301);
    let pick = |offered: &[u32]| dib::preferred_image(offered, png, dib_format);
    assert_eq!(pick(&[dib_format, png]), Some(png));
    assert_eq!(pick(&[dib_format, gif, png]), Some(png));
    assert_eq!(pick(&[gif, png]), Some(gif), "an animation stays one");
    assert_eq!(pick(&[gif, dib_format, png]), Some(gif));
    assert_eq!(pick(&[dib_format]), Some(dib_format));
    assert_eq!(pick(&[]), None);
}
