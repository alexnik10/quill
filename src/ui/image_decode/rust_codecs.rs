//! The decoders that are the same on every platform: the `image` crate
//! (colour-managed with moxcms), jxl-oxide for JPEG XL, resvg for SVG.

use super::{DecodeError, DecodeSize, area_allowed, contained, unpremultiply};
use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use image::{
    DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Pixel, metadata::Orientation,
};
use std::io::Cursor;

fn failed(err: impl std::fmt::Display) -> DecodeError {
    DecodeError::Failed(err.to_string())
}

/// Whether the `image` crate's error means "not a kind it reads" (the
/// system decoder may) or "damaged".
fn raster_error(err: image::ImageError, bytes: &[u8], format: ImageFormat) -> DecodeError {
    match err {
        image::ImageError::Unsupported(_) => DecodeError::Unsupported,
        _ if format == ImageFormat::Jpeg && jpeg_kind_unread(bytes) => DecodeError::Unsupported,
        other => failed(other),
    }
}

/// Whether a JPEG's frame header names a coding zune-jpeg does not decode:
/// anything but 8-bit SOF0 to SOF2 (lossless, differential, arithmetic,
/// 12-bit). zune skips those markers as unknown and then reports a damaged
/// file rather than an unsupported one.
fn jpeg_kind_unread(bytes: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xFF, marker]) = bytes.get(at..at + 2) {
        match marker {
            // A fill byte before a marker.
            0xFF => at += 1,
            // DHT, JPG and DAC share the SOF range.
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return marker > 0xC2 || bytes.get(at + 4).is_some_and(|&bits| bits != 8);
            }
            // The picture starts: no frame header was seen.
            0xDA | 0xD9 => return false,
            _ => {
                let Some(&[high, low]) = bytes.get(at + 2..at + 4) else {
                    return false;
                };
                at += 2 + usize::from(u16::from_be_bytes([high, low]));
            }
        }
    }
    false
}

/// PNG, JPEG, WebP, GIF (first frame), BMP, ICO, TIFF, QOI, TGA.
pub(super) fn decode_raster(
    bytes: &[u8],
    format: ImageFormat,
    size: DecodeSize,
) -> Result<image::RgbaImage, DecodeError> {
    contained(|| {
        let reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut decoder = reader
            .into_decoder()
            .map_err(|err| raster_error(err, bytes, format))?;
        let (width, height) = decoder.dimensions();
        area_allowed(width, height)?;
        let icc = decoder.icc_profile().ok().flatten();
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let image =
            DynamicImage::from_decoder(decoder).map_err(|err| raster_error(err, bytes, format))?;
        Ok(finish(image, icc.as_deref(), orientation, size))
    })
}

/// Scale, colour-manage and turn a decoded picture upright.
fn finish(
    image: DynamicImage,
    icc: Option<&[u8]>,
    orientation: Orientation,
    size: DecodeSize,
) -> image::RgbaImage {
    let target = size.fit((image.width(), image.height()));
    let mut image = if image.color().has_alpha() {
        let mut rgba = image.into_rgba8();
        if target != rgba.dimensions() {
            rgba = shrink(&rgba, target);
        }
        if let Some(icc) = icc {
            to_srgb(&mut rgba, moxcms::Layout::Rgba, icc);
        }
        DynamicImage::ImageRgba8(rgba)
    } else {
        // Shrink the three-channel picture and widen only the result (an
        // RGBA copy of a 12 Mpx photo is 48 MB).
        let mut rgb = image.into_rgb8();
        if target != rgb.dimensions() {
            rgb = shrink(&rgb, target);
        }
        if let Some(icc) = icc {
            to_srgb(&mut rgb, moxcms::Layout::Rgb, icc);
        }
        DynamicImage::ImageRgb8(rgb)
    };
    image.apply_orientation(orientation);
    image.into_rgba8()
}

fn shrink<P>(
    image: &ImageBuffer<P, Vec<u8>>,
    (width, height): (u32, u32),
) -> ImageBuffer<P, Vec<u8>>
where
    P: Pixel<Subpixel = u8> + 'static,
{
    let kind = if P::CHANNEL_COUNT == 4 {
        PixelType::U8x4
    } else {
        PixelType::U8x3
    };
    let simd = || {
        let source = ImageRef::new(image.width(), image.height(), image.as_raw(), kind).ok()?;
        let mut shrunk = Image::new(width, height, kind);
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
            .use_alpha(false);
        Resizer::new().resize(&source, &mut shrunk, &options).ok()?;
        ImageBuffer::from_raw(width, height, shrunk.into_vec())
    };
    simd().unwrap_or_else(|| {
        image::imageops::resize(image, width, height, image::imageops::FilterType::Triangle)
    })
}

/// Convert pixels in the colour space of `icc` to sRGB in place. A profile
/// moxcms cannot use (damaged, or CMYK / gray for RGB pixels) leaves the
/// pixels as they are, which is what other apps show for such files too.
pub(crate) fn to_srgb(pixels: &mut [u8], layout: moxcms::Layout, icc: &[u8]) {
    let Ok(source) = moxcms::ColorProfile::new_from_slice(icc) else {
        return;
    };
    let target = moxcms::ColorProfile::new_srgb();
    let Ok(transform) =
        source.create_transform_8bit(layout, &target, layout, moxcms::TransformOptions::default())
    else {
        return;
    };
    let mut converted = vec![0_u8; pixels.len()];
    if transform.transform(pixels, &mut converted).is_ok() {
        pixels.copy_from_slice(&converted);
    }
}

/// The most memory jxl-oxide may use for one picture.
pub(super) const JXL_MEMORY_LIMIT: usize = 1024 * 1024 * 1024;

/// JPEG XL through jxl-oxide, rendered straight to sRGB (it applies the
/// file's orientation itself).
#[cfg(target_arch = "wasm32")]
pub(super) fn decode_jxl(
    _bytes: &[u8],
    _size: DecodeSize,
) -> Result<image::RgbaImage, DecodeError> {
    Err(DecodeError::Unsupported)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn decode_jxl(bytes: &[u8], size: DecodeSize) -> Result<image::RgbaImage, DecodeError> {
    contained(|| {
        let mut image = read_jxl(bytes, JXL_MEMORY_LIMIT)?;
        area_allowed(image.width(), image.height())?;
        image.set_cms(jxl_oxide::Moxcms);
        image.request_color_encoding(jxl_oxide::EnumColourEncoding::srgb(
            jxl_oxide::RenderingIntent::Relative,
        ));
        let render = image.render_frame(0).map_err(failed)?;
        let mut stream = render.stream();
        let (width, height, channels) = (stream.width(), stream.height(), stream.channels());
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(channels as usize))
            .ok_or(DecodeError::TooLarge)?;
        let mut samples = vec![0_u8; len];
        stream.write_to_buffer(&mut samples);
        let image = match channels {
            1 => image::GrayImage::from_raw(width, height, samples).map(DynamicImage::ImageLuma8),
            2 => image::GrayAlphaImage::from_raw(width, height, samples)
                .map(DynamicImage::ImageLumaA8),
            3 => image::RgbImage::from_raw(width, height, samples).map(DynamicImage::ImageRgb8),
            4 => image::RgbaImage::from_raw(width, height, samples).map(DynamicImage::ImageRgba8),
            _ => None,
        }
        .ok_or_else(|| failed("unexpected JPEG XL channel layout"))?;
        Ok(finish(image, None, Orientation::NoTransforms, size))
    })
}

/// The picture in `bytes`, ready to render, with at most `memory_limit` of
/// jxl-oxide's buffers.
///
/// The file is fed in one piece and the header initialised once, as in
/// `complete::jxl_cut_short`: `JxlImageBuilder::read` feeds 4 KB at a time and
/// parses the header and the whole ICC profile again after each piece.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_jxl(
    bytes: &[u8],
    memory_limit: usize,
) -> Result<jxl_oxide::JxlImage, DecodeError> {
    // jxl-oxide works in f32 planes: cap its memory so a huge file fails
    // instead of aborting on allocation.
    let mut image = jxl_oxide::JxlImage::builder()
        .alloc_tracker(jxl_oxide::AllocTracker::with_limit(memory_limit))
        .build_uninit();
    // Held back: an error past the end of the picture does not matter.
    let fed = image.feed_bytes(&super::jxl_boxes::picture_only(bytes));
    let mut image = match image.try_init().map_err(failed)? {
        jxl_oxide::InitializeResult::Initialized(image) => image,
        jxl_oxide::InitializeResult::NeedMoreData(_) => {
            fed.map_err(failed)?;
            return Err(failed("the file ends inside the image header"));
        }
    };
    if !image.is_loading_done() {
        fed.map_err(failed)?;
        image.finalize().map_err(failed)?;
    }
    Ok(image)
}

/// SVG through resvg, at its own size (scaled to the request), without
/// loading anything the file points at.
pub(super) fn decode_svg(bytes: &[u8], size: DecodeSize) -> Result<image::RgbaImage, DecodeError> {
    contained(|| {
        // Cap nesting depth below `usvg`'s 1024 default so untrusted SVGs fail
        // cleanly instead of overflowing small worker/debug thread stacks.
        const MAX_SVG_DEPTH: u32 = 128;
        let options = resvg::usvg::Options {
            max_depth: MAX_SVG_DEPTH,
            ..resvg::usvg::Options::default()
        };
        let mut resolvers = resvg::usvg::Resolvers::default();
        resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
        let tree = resvg::usvg::Tree::from_data(bytes, &options, &resolvers).map_err(failed)?;
        let natural = tree.size();
        let natural = (
            natural.width().ceil().max(1.0) as u32,
            natural.height().ceil().max(1.0) as u32,
        );
        area_allowed(natural.0, natural.1)?;
        let (width, height) = size.fit(natural);
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| failed("empty SVG canvas"))?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(
                width as f32 / tree.size().width(),
                height as f32 / tree.size().height(),
            ),
            &mut pixmap.as_mut(),
        );
        let mut pixels = pixmap.take();
        unpremultiply(&mut pixels);
        image::RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| failed("SVG canvas size mismatch"))
    })
}
