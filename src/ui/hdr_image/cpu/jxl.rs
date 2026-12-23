//! HDR JPEG XL through jxl-oxide: PQ and HLG files, and linear ones whose
//! intensity target is above SDR's 255 nits. jxl-oxide renders them to PQ
//! with sRGB primaries (an HDR target, so it applies no tone map of its
//! own, and colours outside sRGB come out negative instead of clipped);
//! PQ is absolute, so dividing by the SDR reference white of BT.2408
//! (203 nits) gives 1.0 = SDR white.

use super::{LinearImage, target_size};
use crate::ui::image_decode::{DecodeError, area_allowed, jxl_picture_only, read_jxl};
use jxl_oxide::color::{ColourSpace, Primaries, TransferFunction, WhitePoint};
use jxl_oxide::{EnumColourEncoding, InitializeResult, JxlImage, RenderingIntent};

/// BT.2408's reference white for HDR, in nits.
const SDR_WHITE_NITS: f32 = 203.0;

/// The intensity target JPEG XL assumes for SDR pictures.
const SDR_INTENSITY_TARGET: f32 = 255.0;

/// The most memory jxl-oxide may use for one picture (as for SDR decodes).
const MEMORY_LIMIT: usize = 1024 * 1024 * 1024;

/// The largest HDR JPEG XL decoded: jxl-oxide renders at full size, and the
/// converted pixels are a second full-size float copy; each is 16 bytes a
/// pixel, so this many pixels hold about 1 GB at once. Larger ones show in
/// SDR.
const MAX_PIXELS: u64 = 32_000_000;

/// Samples converted at a time, so no full-size sample buffer exists next
/// to the pixels.
const ROW_CHUNK_PIXELS: usize = 4096;

fn failed(err: impl std::fmt::Display) -> DecodeError {
    DecodeError::Failed(err.to_string())
}

fn is_hdr(image: &JxlImage) -> bool {
    image.hdr_type().is_some()
        || image.image_header().metadata.tone_mapping.intensity_target > SDR_INTENSITY_TARGET
}

/// Whether the JPEG XL whose first bytes are `head` is HDR (header only).
pub(super) fn probe(head: &[u8]) -> bool {
    let mut uninit = JxlImage::builder().build_uninit();
    if uninit.feed_bytes(&jxl_picture_only(head)).is_err() {
        return false;
    }
    match uninit.try_init() {
        Ok(InitializeResult::Initialized(image)) => is_hdr(&image),
        _ => false,
    }
}

/// The HDR rendition of `bytes`, long edge at most `long_edge`;
/// `Ok(None)` for an SDR file.
pub(super) fn decode(bytes: &[u8], long_edge: u32) -> Result<Option<LinearImage>, DecodeError> {
    let mut image = read_jxl(bytes, MEMORY_LIMIT)?;
    if !is_hdr(&image) {
        return Ok(None);
    }
    area_allowed(image.width(), image.height())?;
    if u64::from(image.width()) * u64::from(image.height()) > MAX_PIXELS {
        return Ok(None);
    }
    image.set_cms(jxl_oxide::Moxcms);
    image.request_color_encoding(EnumColourEncoding {
        colour_space: ColourSpace::Rgb,
        white_point: WhitePoint::D65,
        primaries: Primaries::Srgb,
        tf: TransferFunction::Pq,
        rendering_intent: RenderingIntent::Relative,
    });
    let render = image.render_frame(0).map_err(failed)?;
    // The stream applies the file's orientation.
    let mut stream = render.stream();
    let (width, height, channels) = (stream.width(), stream.height(), stream.channels());
    let channels = (channels as usize).max(1);
    let total = (width as usize)
        .checked_mul(height as usize)
        .ok_or(DecodeError::TooLarge)?;
    total.checked_mul(channels).ok_or(DecodeError::TooLarge)?;
    let to_linear = |value: f32| pq_to_nits(value) / SDR_WHITE_NITS;
    // Converted a chunk of pixels at a time straight from the stream into
    // the final buffer: no full-size sample copy next to it.
    let mut pixels: Vec<[f32; 4]> = Vec::with_capacity(total);
    let mut chunk = vec![0.0_f32; ROW_CHUNK_PIXELS * channels];
    while pixels.len() < total {
        let want = (total - pixels.len()).min(ROW_CHUNK_PIXELS) * channels;
        let Some(window) = chunk.get_mut(..want) else {
            break;
        };
        let written = stream.write_to_buffer(window);
        let Some(filled) = chunk.get(..written.min(want)) else {
            break;
        };
        if filled.is_empty() {
            break;
        }
        pixels.extend(filled.chunks_exact(channels).map(|pixel| match *pixel {
            [gray] => [to_linear(gray), to_linear(gray), to_linear(gray), 1.0],
            [gray, alpha] => [to_linear(gray), to_linear(gray), to_linear(gray), alpha],
            [red, green, blue] => [to_linear(red), to_linear(green), to_linear(blue), 1.0],
            [red, green, blue, alpha, ..] => {
                [to_linear(red), to_linear(green), to_linear(blue), alpha]
            }
            [] => [0.0; 4],
        }));
    }
    drop(stream);
    drop(render);
    if pixels.len() < total {
        return Err(failed("the JPEG XL stream ended early"));
    }
    let linear = LinearImage {
        width,
        height,
        pixels,
    };
    Ok(Some(scaled(linear, long_edge)))
}

/// The SMPTE ST 2084 (PQ) curve, decoded to nits. Negative values (colours
/// outside the primaries) stay negative.
pub(super) fn pq_to_nits(encoded: f32) -> f32 {
    const M1: f32 = 0.159_301_76;
    const M2: f32 = 78.843_75;
    const C1: f32 = 0.835_937_5;
    const C2: f32 = 18.851_563;
    const C3: f32 = 18.687_5;
    let power = encoded.abs().powf(1.0 / M2);
    let linear = ((power - C1).max(0.0) / (C2 - C3 * power)).powf(1.0 / M1);
    (linear * 10_000.0).copysign(encoded)
}

/// `image` shrunk so its long edge fits (straight alpha, so a box of
/// pixels averages as it should for an opaque still).
fn scaled(image: LinearImage, long_edge: u32) -> LinearImage {
    let (width, height) = (image.width, image.height);
    let (target_width, target_height) = target_size((width, height), long_edge);
    if (target_width, target_height) == (width, height) {
        return image;
    }
    let Some(buffer) = image::Rgba32FImage::from_raw(width, height, image.pixels.into_flattened())
    else {
        return LinearImage {
            width,
            height,
            pixels: Vec::new(),
        };
    };
    let resized = image::imageops::resize(
        &buffer,
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    );
    let pixels = resized.into_raw().as_chunks::<4>().0.to_vec();
    LinearImage {
        width: target_width,
        height: target_height,
        pixels,
    }
}

#[cfg(test)]
mod reader_tests {
    use super::decode;
    use crate::ui::image_decode::jxl_tests::{fixture, icc_reads, split_with_unreadable_brob};

    /// The HDR reader feeds the file as the SDR one does: a large profile
    /// is read once, not again after every 4 KB.
    #[test]
    fn the_hdr_reader_reads_the_icc_profile_once() {
        let bytes = fixture("icc.jxl");
        assert_eq!(
            icc_reads(|| {
                assert!(matches!(decode(&bytes, 4096), Ok(None)), "an SDR file");
            }),
            1
        );
    }

    #[test]
    fn the_hdr_reader_never_unpacks_a_brob_box() {
        assert!(matches!(
            decode(&split_with_unreadable_brob(), 4096),
            Ok(None)
        ));
    }
}
