//! The wallpaper thread's half: reads photo and pattern files and renders a
//! [`Wallpaper`] at an exact pixel size (tdesktop `PrepareBackgroundImage`
//! plus `CacheBackground`). Everything here runs off the UI thread; the
//! pixel maths lives in `quill::wallpaper_raster`.
#![deny(clippy::indexing_slicing)]

use super::wallpaper::Wallpaper;
use quill::wallpaper_raster::{
    BLUR_RADIUS, BLUR_SIDE, FillSampler, MAX_IMAGE_SIDE, Mask, MixTable, PatternMix, Raster, blur,
    compose_fill, compose_pattern, cover_rects, fit_within, long_image_crop, pattern_tile_size,
    tile,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A rendered background and where its top-left corner sits in the area
/// (a covering photo may overhang by a pixel).
pub(super) struct Picture {
    pub raster: Raster,
    pub x: i32,
    pub y: i32,
    /// Display extent in area device pixels (`image_bounds` scales `raster`
    /// to fill this size on the GPU when rendered below native resolution).
    pub display: (u32, u32),
}

/// Solid and gradient fills stretch cleanly on the GPU; cap them just above
/// `MetalAtlas`'s 512 px dedicated-texture threshold so they get dedicated
/// `clamp_to_edge` textures without 50 MB allocations.
const FILL_MAX_SIDE: u32 = 516;
/// Cap extreme Retina pattern composites to bound GPU surface memory while
/// keeping standard viewports 1:1.
const PATTERN_MAX_SIDE: u32 = 2560;
/// Rasterize SVG patterns in horizontal strips so large tile masks do not
/// allocate a full-size 32-bit `tiny_skia::Pixmap` just to read its alpha.
const MASK_BAND_ROWS: u32 = 256;

/// What a render made: the whole wallpaper, or only its fill because the
/// pattern file could not be read (good enough to paint, but the cache
/// asks again later).
pub(super) enum Rendered {
    Whole(Picture),
    FillOnly(Picture),
}

impl Rendered {
    pub(super) fn is_whole(&self) -> bool {
        matches!(self, Self::Whole(_))
    }

    #[cfg(test)]
    fn picture(&self) -> &Picture {
        match self {
            Self::Whole(picture) | Self::FillOnly(picture) => picture,
        }
    }

    pub(super) fn into_picture(self) -> Picture {
        match self {
            Self::Whole(picture) | Self::FillOnly(picture) => picture,
        }
    }
}

/// A decoded pattern file.
enum Pattern {
    /// TGV (gzipped SVG) or plain SVG, rasterised at each tile size.
    Svg(Box<resvg::usvg::Tree>),
    Png(image::RgbaImage),
}

impl Pattern {
    fn read(path: &Path) -> Option<Self> {
        let data = std::fs::read(path).ok()?;
        if data.starts_with(&[0x89, b'P', b'N', b'G']) {
            return Some(Self::Png(image::load_from_memory(&data).ok()?.to_rgba8()));
        }
        // `Tree::from_data` unzips TGV itself (resvg feature `svgz`).
        const MAX_SVG_DEPTH: u32 = 128;
        let options = resvg::usvg::Options {
            max_depth: MAX_SVG_DEPTH,
            ..resvg::usvg::Options::default()
        };
        let mut resolvers = resvg::usvg::Resolvers::default();
        resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
        let tree = resvg::usvg::Tree::from_data(&data, &options, &resolvers).ok()?;
        let size = tree.size();
        (size.width() > 0.0 && size.height() > 0.0).then(|| Self::Svg(Box::new(tree)))
    }

    fn size(&self) -> (f32, f32) {
        match self {
            Self::Svg(tree) => (tree.size().width(), tree.size().height()),
            Self::Png(image) => (image.width() as f32, image.height() as f32),
        }
    }

    /// The pattern's coverage at exactly `width` x `height`.
    fn mask(&self, width: u32, height: u32) -> Option<Mask> {
        let alpha = match self {
            Self::Svg(tree) => {
                let size = tree.size();
                if width == 0 || height == 0 {
                    return None;
                }
                let band_cap = height.min(MASK_BAND_ROWS);
                let mut pixmap = resvg::tiny_skia::Pixmap::new(width, band_cap)?;
                let mut alpha =
                    Vec::with_capacity((width as usize).saturating_mul(height as usize));
                let sx = width as f32 / size.width();
                let sy = height as f32 / size.height();
                let mut y0 = 0u32;
                while y0 < height {
                    let band_h = (height - y0).min(MASK_BAND_ROWS);
                    pixmap.fill(resvg::tiny_skia::Color::TRANSPARENT);
                    resvg::render(
                        tree,
                        resvg::tiny_skia::Transform::from_scale(sx, sy)
                            .post_translate(0.0, -(y0 as f32)),
                        &mut pixmap.as_mut(),
                    );
                    let count = (width as usize).saturating_mul(band_h as usize);
                    alpha.extend(pixmap.pixels().iter().take(count).map(|p| p.alpha()));
                    y0 += band_h;
                }
                alpha
            }
            Self::Png(image) => {
                image::imageops::resize(image, width, height, image::imageops::FilterType::Triangle)
                    .pixels()
                    .map(|p| p.0[3])
                    .collect()
            }
        };
        Some(Mask {
            width,
            height,
            alpha,
        })
    }
}

/// Files the thread read recently, so a resize re-renders without
/// decoding again. Two of each: the chat on screen and the one before.
#[derive(Default)]
pub(super) struct Sources {
    photos: Vec<((PathBuf, bool), Arc<Raster>)>,
    patterns: Vec<(PathBuf, Arc<Pattern>)>,
    masks: Vec<((PathBuf, u32, u32), Arc<Mask>)>,
}

const KEEP: usize = 2;

/// The value for `key`, made once and kept among the last [`KEEP`]. A
/// failure is not kept: a file that could not be read a moment ago (it was
/// being rewritten) is read again by the next render.
fn remember<K: PartialEq, V: Clone>(
    list: &mut Vec<(K, V)>,
    key: K,
    make: impl FnOnce() -> Option<V>,
) -> Option<V> {
    if let Some(at) = list.iter().position(|(k, _)| *k == key) {
        let entry = list.remove(at);
        let value = entry.1.clone();
        list.push(entry);
        return Some(value);
    }
    let value = make()?;
    if list.len() >= KEEP {
        list.remove(0);
    }
    list.push((key, value.clone()));
    Some(value)
}

/// A photo as tdesktop prepares it: long images trimmed to 40:1, at most
/// 2960 px a side, and for Blur fitted in 900 px and blurred.
fn read_photo(path: &Path, blurred: bool) -> Option<Raster> {
    let mut image = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?
        .to_rgba8();
    if let Some(crop) = long_image_crop(image.width(), image.height()) {
        image = image::imageops::crop_imm(
            &image,
            crop.x as u32,
            crop.y as u32,
            crop.width,
            crop.height,
        )
        .to_image();
    }
    let side = if blurred { BLUR_SIDE } else { MAX_IMAGE_SIDE };
    let (w, h) = fit_within(image.width(), image.height(), side);
    if (w, h) != image.dimensions() {
        image = image::imageops::resize(&image, w, h, image::imageops::FilterType::Triangle);
    }
    let (w, h) = image.dimensions();
    let mut raster = Raster::from_rgba(w, h, image.into_raw());
    if blurred {
        blur(&mut raster, BLUR_RADIUS);
    }
    Some(raster)
}

/// `source`'s `from` part scaled to `width` x `height` (Qt's smooth
/// scaling; channel order does not matter to the filter).
fn crop_scale(
    source: &Raster,
    from: quill::wallpaper_raster::PixelRect,
    width: u32,
    height: u32,
) -> Option<Raster> {
    let view = image::RgbaImage::from_raw(source.width, source.height, source.bgra.clone())?;
    let part = image::imageops::crop_imm(
        &view,
        from.x.max(0) as u32,
        from.y.max(0) as u32,
        from.width,
        from.height,
    )
    .to_image();
    let scaled = image::imageops::resize(
        &part,
        width.max(1),
        height.max(1),
        image::imageops::FilterType::Triangle,
    );
    Some(Raster {
        width: scaled.width(),
        height: scaled.height(),
        bgra: scaled.into_raw(),
    })
}

impl Sources {
    /// Drop cached decoded photos and pattern alpha masks when idle while
    /// keeping the lightweight parsed SVG pattern trees.
    pub(super) fn clear_decoded(&mut self) {
        self.photos.clear();
        self.masks.clear();
    }

    /// `wallpaper` over a `width` x `height` pixel area; `None` when there
    /// is nothing to draw (a missing photo).
    pub(super) fn render(
        &mut self,
        wallpaper: &Wallpaper,
        width: u32,
        height: u32,
    ) -> Option<Rendered> {
        if width == 0 || height == 0 {
            return None;
        }
        let whole = |raster| {
            Rendered::Whole(Picture {
                raster,
                x: 0,
                y: 0,
                display: (width, height),
            })
        };
        match wallpaper {
            Wallpaper::Solid(color) => {
                let (rw, rh) = fit_within(width, height, FILL_MAX_SIDE);
                Some(whole(compose_fill(
                    &FillSampler::new(&quill::telegram::envelope::BackgroundFill::Solid(*color)),
                    rw,
                    rh,
                )))
            }
            Wallpaper::Fill(fill, rotation) => {
                let (rw, rh) = fit_within(width, height, FILL_MAX_SIDE);
                Some(whole(compose_fill(
                    &FillSampler::rotated(fill, *rotation),
                    rw,
                    rh,
                )))
            }
            Wallpaper::Pattern {
                fill,
                path,
                intensity,
                inverted,
                rotation,
            } => {
                let sampler = FillSampler::rotated(fill, *rotation);
                let pattern = remember(&mut self.patterns, path.clone(), || {
                    Pattern::read(path).map(Arc::new)
                });
                // Until the pattern reads, the fill shows alone (tdesktop
                // paints the gradient while the pattern loads); a pattern
                // over black shows black, never its bare fill.
                let Some(pattern) = pattern else {
                    let (rw, rh) = fit_within(width, height, FILL_MAX_SIDE);
                    let raster = if super::wallpaper::pattern_on_black(*intensity, *inverted) {
                        Raster::black(rw, rh)
                    } else {
                        compose_fill(&sampler, rw, rh)
                    };
                    return Some(Rendered::FillOnly(Picture {
                        raster,
                        x: 0,
                        y: 0,
                        display: (width, height),
                    }));
                };
                let (rw, rh) = fit_within(width, height, PATTERN_MAX_SIDE);
                let (pw, ph) = pattern.size();
                let (tw, th) = pattern_tile_size(pw, ph, rh);
                let mask = remember(&mut self.masks, (path.clone(), tw, th), || {
                    pattern.mask(tw, th).map(Arc::new)
                })?;
                let table = MixTable::new(PatternMix::new(&fill.colors(), *intensity, *inverted));
                Some(whole(compose_pattern(&sampler, &table, &mask, rw, rh)))
            }
            Wallpaper::Image {
                path,
                blurred,
                tiled,
                ..
            } => {
                let photo = remember(&mut self.photos, (path.clone(), *blurred), || {
                    read_photo(path, *blurred).map(Arc::new)
                })?;
                if *tiled {
                    return Some(whole(tile(&photo, width, height)));
                }
                let (from, to) = cover_rects(width, height, photo.width, photo.height);
                let (rw, rh) = if *blurred {
                    fit_within(to.width, to.height, BLUR_SIDE)
                } else if to.width.max(to.height) > FILL_MAX_SIDE
                    && (to.width > from.width || to.height > from.height)
                {
                    fit_within(
                        to.width,
                        to.height,
                        from.width.max(from.height).max(FILL_MAX_SIDE),
                    )
                } else {
                    (to.width, to.height)
                };
                let raster = crop_scale(&photo, from, rw, rh)?;
                Some(Rendered::Whole(Picture {
                    raster,
                    x: to.x,
                    y: to.y,
                    display: (to.width, to.height),
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pattern, Sources, remember};
    use crate::ui::wallpaper::Wallpaper;
    use quill::telegram::envelope::BackgroundFill;

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20" viewBox="0 0 10 20"><rect x="0" y="0" width="5" height="20"/></svg>"#;

    fn scratch(name: &str, data: &[u8]) -> std::path::PathBuf {
        let dir = quill::scratch::process_dir("quill-wallpaper");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, data).unwrap();
        path
    }

    #[test]
    fn svg_and_tgv_patterns_rasterise_at_the_tile_size() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        let svg = Pattern::read(&scratch("p.svg", SVG.as_bytes())).expect("svg");
        assert_eq!(svg.size(), (10.0, 20.0));
        let mask = svg.mask(8, 16).unwrap();
        assert_eq!(mask.alpha.len(), 128);
        assert_eq!(mask.alpha[0], 255, "left half covered");
        assert_eq!(mask.alpha[7], 0, "right half clear");
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(SVG.as_bytes()).unwrap();
        let tgv = Pattern::read(&scratch("p.tgv", &gz.finish().unwrap())).expect("tgv");
        assert_eq!(tgv.mask(8, 16), svg.mask(8, 16));
        assert!(Pattern::read(&scratch("bad.tgv", b"not a pattern")).is_none());
    }

    #[test]
    fn svg_pattern_ignores_external_image_href() {
        let target = scratch(
            "external-pattern.svg",
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#000"/></svg>"##,
        );
        let escaped = target
            .to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;");
        let outer_svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="file:///etc/passwd" width="10" height="10"/><image href="{escaped}" width="10" height="10"/></svg>"#
        );
        let outer =
            Pattern::read(&scratch("outer-external.svg", outer_svg.as_bytes())).expect("svg");
        let mask = outer.mask(8, 8).unwrap();
        assert!(mask.alpha.iter().all(|&a| a == 0));
    }

    #[test]
    fn png_patterns_use_their_alpha() {
        let img = image::RgbaImage::from_fn(4, 4, |x, _| {
            image::Rgba([0, 0, 0, if x < 2 { 255 } else { 0 }])
        });
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let pattern = Pattern::read(&scratch("p.png", &png)).expect("png");
        let mask = pattern.mask(4, 4).unwrap();
        assert_eq!(mask.alpha[0], 255);
        assert_eq!(mask.alpha[3], 0);
    }

    #[test]
    fn patterns_compose_at_the_area_size_and_photos_cover_or_tile() {
        let mut sources = Sources::default();
        let path = scratch("area.svg", SVG.as_bytes());
        let pattern = Wallpaper::Pattern {
            fill: BackgroundFill::Freeform(vec![0xffffff, 0xeeeeee, 0xdddddd, 0xcccccc]),
            path: path.clone(),
            intensity: 50,
            inverted: false,
            rotation: 0,
        };
        let out = sources.render(&pattern, 60, 40).unwrap();
        assert_eq!(
            (out.picture().raster.width, out.picture().raster.height),
            (60, 40)
        );
        // The pattern darkens somewhere and leaves the fill elsewhere.
        let reds: std::collections::HashSet<u8> = out
            .picture()
            .raster
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[2])
            .collect();
        assert!(reds.len() > 4);

        let photo = image::RgbaImage::from_fn(30, 10, |x, _| image::Rgba([x as u8 * 8, 0, 0, 255]));
        let photo_path = scratch("photo.png", &{
            let mut png = Vec::new();
            image::DynamicImage::ImageRgba8(photo)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            png
        });
        let cover = Wallpaper::Image {
            path: photo_path.clone(),
            blurred: false,
            tiled: false,
        };
        let out = sources.render(&cover, 20, 20).unwrap();
        assert_eq!(
            (out.picture().raster.width, out.picture().raster.height),
            (20, 20)
        );
        let tiled = Wallpaper::Image {
            path: photo_path.clone(),
            blurred: false,
            tiled: true,
        };
        let out = sources.render(&tiled, 70, 25).unwrap();
        assert_eq!(
            (out.picture().raster.width, out.picture().raster.height),
            (70, 25)
        );
        assert_eq!(
            out.picture().raster.pixel(0, 0),
            out.picture().raster.pixel(30, 10),
            "repeats"
        );
        let blurred = Wallpaper::Image {
            path: photo_path,
            blurred: true,
            tiled: false,
        };
        assert!(sources.render(&blurred, 20, 20).is_some());
        let missing = Wallpaper::Image {
            path: "/nonexistent/quill.jpg".into(),
            blurred: false,
            tiled: false,
        };
        assert!(sources.render(&missing, 20, 20).is_none());
    }

    #[test]
    fn sources_keep_only_the_last_two() {
        let mut list: Vec<(u8, u8)> = Vec::new();
        let mut made = 0;
        for key in [1, 2, 1, 3, 1] {
            remember(&mut list, key, || {
                made += 1;
                Some(key)
            });
        }
        assert_eq!(made, 3, "1 and 2 made, 1 reused, 3 made, 1 kept");
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn a_failed_read_is_made_again_not_remembered() {
        let mut list: Vec<(u8, u8)> = Vec::new();
        let mut tries = 0;
        for _ in 0..2 {
            let got = remember(&mut list, 1, || {
                tries += 1;
                (tries > 1).then_some(9)
            });
            assert_eq!(got.is_some(), tries > 1);
        }
        assert_eq!(tries, 2);
        assert_eq!(list, vec![(1, 9)]);
    }

    #[test]
    fn an_unreadable_pattern_paints_the_fill_but_is_not_complete() {
        let mut sources = Sources::default();
        let pattern = Wallpaper::Pattern {
            fill: BackgroundFill::Solid(0x336699),
            path: "/nonexistent/quill-pattern.svg".into(),
            intensity: 50,
            inverted: false,
            rotation: 0,
        };
        let out = sources.render(&pattern, 8, 8).unwrap();
        assert!(!out.is_whole());
        let solid = sources.render(&Wallpaper::Solid(0x336699), 8, 8).unwrap();
        assert!(solid.is_whole());
    }

    #[test]
    fn banded_svg_mask_matches_full_pass_and_clear_decoded_keeps_patterns() {
        let striped_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="600" viewBox="0 0 64 600"><rect x="0" y="0" width="32" height="300" fill="black"/><rect x="32" y="300" width="32" height="300" fill="black"/></svg>"#;
        let striped_path = scratch("banded-rect.svg", striped_svg.as_bytes());
        let striped = Pattern::read(&striped_path).expect("rect svg");
        let striped_mask = striped.mask(64, 600).expect("striped mask");
        let Pattern::Svg(ref striped_tree) = striped else {
            panic!("expected SVG pattern");
        };
        let mut striped_full = resvg::tiny_skia::Pixmap::new(64, 600).expect("full rect pixmap");
        resvg::render(
            striped_tree,
            resvg::tiny_skia::Transform::identity(),
            &mut striped_full.as_mut(),
        );
        assert_eq!(
            striped_mask.alpha,
            striped_full
                .pixels()
                .iter()
                .map(|p| p.alpha())
                .collect::<Vec<_>>()
        );

        let diagonal_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="600" viewBox="0 0 120 600"><path d="M 0 0 C 40 200 80 400 120 600 L 0 600 Z" fill="black"/></svg>"#;
        let path = scratch("banded.svg", diagonal_svg.as_bytes());
        let pattern = Pattern::read(&path).expect("svg");
        let mask = pattern.mask(120, 600).expect("banded mask");

        let Pattern::Svg(ref tree) = pattern else {
            panic!("expected SVG pattern");
        };
        let mut full = resvg::tiny_skia::Pixmap::new(120, 600).expect("full pixmap");
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::identity(),
            &mut full.as_mut(),
        );
        let expected: Vec<u8> = full.pixels().iter().map(|p| p.alpha()).collect();
        assert_eq!(mask.alpha.len(), expected.len());
        let max_diff = mask
            .alpha
            .iter()
            .zip(expected.iter())
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap_or(0);
        assert!(max_diff <= 16, "unexpected curve diff: {max_diff}");

        let mut sources = Sources::default();
        let wp = Wallpaper::Pattern {
            fill: BackgroundFill::Freeform(vec![0x112233, 0x223344, 0x334455, 0x445566]),
            path,
            intensity: 40,
            inverted: false,
            rotation: 0,
        };
        assert!(sources.render(&wp, 120, 600).is_some());
        assert_eq!(sources.patterns.len(), 1);
        assert_eq!(sources.masks.len(), 1);
        sources.clear_decoded();
        assert_eq!(sources.patterns.len(), 1);
        assert!(sources.masks.is_empty());
        assert!(sources.photos.is_empty());
    }

    #[test]
    fn fills_and_extreme_patterns_scale_below_full_retina_while_keeping_display() {
        let mut sources = Sources::default();
        let fill = Wallpaper::Fill(
            BackgroundFill::Freeform(vec![0x112233, 0x223344, 0x334455, 0x445566]),
            0,
        );
        let rendered = sources.render(&fill, 4610, 2814).unwrap();
        let pic = rendered.picture();
        assert_eq!(pic.display, (4610, 2814));
        assert_eq!((pic.raster.width, pic.raster.height), (516, 315));
    }

    #[test]
    fn an_unreadable_dark_pattern_paints_black_not_its_fill() {
        let mut sources = Sources::default();
        let pattern = Wallpaper::Pattern {
            fill: BackgroundFill::Solid(0x8e9dec),
            path: "/nonexistent/quill-pattern.svg".into(),
            intensity: -50,
            inverted: false,
            rotation: 0,
        };
        let out = sources.render(&pattern, 8, 8).unwrap();
        assert!(!out.is_whole());
        assert_eq!(
            out.picture().raster,
            quill::wallpaper_raster::Raster::black(8, 8)
        );
    }
}
