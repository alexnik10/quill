//! The text tool's look (tdesktop `scene_item_text.cpp`): DemiBold text in
//! one of five typefaces, wrapped at 80% of the canvas, on a per-line
//! rounded background in one of four styles, emoji in colour. Laid out with
//! cosmic-text from the same font database the widgets use; outlines are
//! filled with tiny-skia so the text stays sharp at any zoom.
#![deny(clippy::indexing_slicing)]

use crate::ui::widget_runtime::fonts;
use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Family, Metrics, Shaping, Stretch, Style, Weight, Wrap,
};
use quill::story_scene::{Alignment, CANVAS_WIDTH, Rgba, TextItem, TextStyle, Typeface};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Transform};

/// Background padding around the text block, of the font size
/// (`kPaddingFactor`); none for Plain.
const PADDING_FACTOR: f64 = 0.4;
/// Each line's background reaches this far past its text, and its corners
/// round by as much (`kLinePadHFactor`, `kCornerRadiusFactor`).
const LINE_PAD_FACTOR: f64 = 1.0 / 3.0;
/// Text wraps at this share of the canvas's short side.
const MAX_WIDTH_FACTOR: f64 = 0.8;
const MIN_CONTENT_WIDTH: f64 = 20.0;
/// Lines whose edges are this close (in radii) share an edge.
const MERGE_RADIUS_FACTOR: f64 = 1.5;
const LINE_HEIGHT_FACTOR: f32 = 1.22;
/// A new text's font size: the short side over 15.
pub(super) const DEFAULT_FONT_DIVISOR: f64 = 15.0;
/// Typing shrinks the font in x0.9 steps once the text is taller than a
/// third of the canvas, down to the short side over 50.
pub(super) const AUTO_SHRINK_HEIGHT: f64 = 1.0 / 3.0;
pub(super) const MIN_FONT_DIVISOR: f64 = 50.0;
const FRAMED_BRIGHTNESS: f64 = 0.721;
const SEMI_BRIGHTNESS: f64 = 0.25;

fn padding(text: &TextItem) -> f64 {
    if text.style == TextStyle::Plain {
        0.0
    } else {
        (text.font_size * PADDING_FACTOR).trunc()
    }
}

fn attrs(typeface: Typeface) -> Attrs<'static> {
    let base = Attrs::new().weight(Weight::SEMIBOLD);
    match typeface {
        Typeface::Default => base.family(Family::SansSerif),
        Typeface::Italic => base.family(Family::SansSerif).style(Style::Italic),
        Typeface::Serif => base.family(Family::Serif),
        Typeface::Condensed => base.family(Family::SansSerif).stretch(Stretch::Condensed),
        Typeface::Monospace => base.family(Family::Monospace),
    }
}

/// The text's colour and its background's, by style.
pub(super) fn colors(text: &TextItem) -> (Rgba, Option<Rgba>) {
    let color = text.color;
    let bright = color.brightness();
    match text.style {
        TextStyle::Plain => (color, None),
        TextStyle::Framed => (
            if bright >= FRAMED_BRIGHTNESS {
                Rgba::BLACK
            } else {
                Rgba::WHITE
            },
            Some(color),
        ),
        TextStyle::SemiTransparent => (
            color,
            Some(if bright >= SEMI_BRIGHTNESS {
                Rgba::BLACK.with_alpha(0x99)
            } else {
                Rgba::WHITE.with_alpha(0x99)
            }),
        ),
        TextStyle::Opaque => (
            color,
            Some(if bright >= SEMI_BRIGHTNESS {
                Rgba::BLACK
            } else {
                Rgba::WHITE
            }),
        ),
    }
}

fn skia(color: Rgba) -> Color {
    Color::from_rgba8(color.r, color.g, color.b, color.a)
}

/// One laid-out line, in pixels at the scale it was laid out for.
struct Line {
    left: f32,
    width: f32,
    top: f32,
    height: f32,
}

/// The text laid out at `scale` pixels per canvas pixel.
struct Laid {
    buffer: Buffer,
    lines: Vec<Line>,
    /// The text block's size, without padding.
    width: f32,
    height: f32,
}

fn lay_out(text: &TextItem, scale: f32) -> Laid {
    let size = (text.font_size as f32 * scale).max(1.0);
    let pad = padding(text) as f32 * scale;
    let max_width = ((CANVAS_WIDTH * MAX_WIDTH_FACTOR) as f32 * scale - 2.0 * pad)
        .max(MIN_CONTENT_WIDTH as f32 * scale);
    let shown = if text.text.is_empty() {
        " "
    } else {
        &text.text
    };
    fonts::with_font_system(|system, _| {
        let mut buffer = Buffer::new(system, Metrics::new(size, size * LINE_HEIGHT_FACTOR));
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some(max_width), None);
        buffer.set_text(shown, &attrs(text.typeface), Shaping::Advanced, None);
        buffer.shape_until_scroll(system, false);
        let mut lines = Vec::new();
        for run in buffer.layout_runs() {
            lines.push(Line {
                left: 0.0,
                width: run.line_w,
                top: run.line_top,
                height: run.line_height,
            });
        }
        let width = lines
            .iter()
            .map(|line| line.width)
            .fold(MIN_CONTENT_WIDTH as f32 * scale, f32::max)
            .ceil();
        for line in &mut lines {
            line.left = match text.align {
                Alignment::Left => 0.0,
                Alignment::Center => (width - line.width) / 2.0,
                Alignment::Right => width - line.width,
            };
        }
        let height = lines
            .last()
            .map_or(size * LINE_HEIGHT_FACTOR, |line| line.top + line.height);
        Laid {
            buffer,
            lines,
            width,
            height,
        }
    })
}

/// A plain paragraph for a drawn card (a reposted post): one weight and
/// colour, wrapped at a width, cut after some lines.
pub(super) struct Paragraph {
    laid: Laid,
}

impl Paragraph {
    pub(super) fn lay_out(
        text: &str,
        size: f32,
        bold: bool,
        max_width: f32,
        max_lines: usize,
    ) -> Self {
        let attrs = Attrs::new().family(Family::SansSerif).weight(if bold {
            Weight::SEMIBOLD
        } else {
            Weight::NORMAL
        });
        fonts::with_font_system(|system, _| {
            let mut buffer = Buffer::new(system, Metrics::new(size, size * LINE_HEIGHT_FACTOR));
            buffer.set_wrap(Wrap::WordOrGlyph);
            buffer.set_size(Some(max_width.max(1.0)), None);
            buffer.set_text(text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(system, false);
            let lines: Vec<Line> = buffer
                .layout_runs()
                .take(max_lines)
                .map(|run| Line {
                    left: 0.0,
                    width: run.line_w,
                    top: run.line_top,
                    height: run.line_height,
                })
                .collect();
            let width = lines
                .iter()
                .map(|line| line.width)
                .fold(0.0, f32::max)
                .ceil();
            let height = lines.last().map_or(0.0, |line| line.top + line.height);
            Self {
                laid: Laid {
                    buffer,
                    lines,
                    width,
                    height,
                },
            }
        })
    }

    pub(super) fn size(&self) -> (f32, f32) {
        (self.laid.width, self.laid.height)
    }

    pub(super) fn draw(&self, pixmap: &mut Pixmap, origin: (f32, f32), color: Rgba) {
        draw_glyphs(pixmap, &self.laid, origin, color);
    }
}

/// The item's size on the canvas for its text, font and style: the text
/// block plus its padding.
pub(super) fn text_size(text: &TextItem) -> (f64, f64) {
    let laid = lay_out(text, 1.0);
    let pad = padding(text);
    let line_pad = if text.style == TextStyle::Plain {
        0.0
    } else {
        text.font_size * LINE_PAD_FACTOR
    };
    (
        f64::from(laid.width) + 2.0 * pad.max(line_pad),
        f64::from(laid.height) + 2.0 * pad,
    )
}

/// The background: each non-empty line's rectangle, widened, with edges
/// that nearly line up snapped together, filled as one shape so a
/// translucent background never doubles where lines meet.
fn background(laid: &Laid, origin: (f32, f32), font: f32) -> Option<tiny_skia::Path> {
    let pad = font * LINE_PAD_FACTOR as f32;
    let radius = pad;
    let mut rects: Vec<(f32, f32, f32, f32)> = laid
        .lines
        .iter()
        .filter(|line| line.width >= 1.0)
        .map(|line| {
            (
                origin.0 + line.left - pad,
                origin.1 + line.top,
                origin.0 + line.left + line.width + pad,
                origin.1 + line.top + line.height,
            )
        })
        .collect();
    let merge = radius * MERGE_RADIUS_FACTOR as f32;
    for index in 1..rects.len() {
        let (Some(&previous), Some(current)) = (rects.get(index - 1), rects.get(index)) else {
            continue;
        };
        let mut current = *current;
        if (current.0 - previous.0).abs() < merge {
            current.0 = current.0.min(previous.0);
        }
        if (current.2 - previous.2).abs() < merge {
            current.2 = current.2.max(previous.2);
        }
        if let Some(slot) = rects.get_mut(index) {
            *slot = current;
        }
        if let Some(previous_slot) = rects.get_mut(index - 1) {
            if (current.0 - previous_slot.0).abs() < merge {
                previous_slot.0 = current.0;
            }
            if (current.2 - previous_slot.2).abs() < merge {
                previous_slot.2 = current.2;
            }
        }
    }
    let mut path = PathBuilder::new();
    for (left, top, right, bottom) in rects {
        push_rounded(&mut path, left, top, right, bottom, radius);
    }
    path.finish()
}

/// A rounded rectangle, clockwise.
pub(super) fn push_rounded(
    path: &mut PathBuilder,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    radius: f32,
) {
    let r = radius
        .min((right - left) / 2.0)
        .min((bottom - top) / 2.0)
        .max(0.0);
    // Circle quarter as a cubic: 0.5523 of the radius.
    let k = r * 0.552_284_8;
    path.move_to(left + r, top);
    path.line_to(right - r, top);
    path.cubic_to(right - r + k, top, right, top + r - k, right, top + r);
    path.line_to(right, bottom - r);
    path.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    path.line_to(left + r, bottom);
    path.cubic_to(left + r - k, bottom, left, bottom - r + k, left, bottom - r);
    path.line_to(left, top + r);
    path.cubic_to(left, top + r - k, left + r - k, top, left + r, top);
    path.close();
}

/// The text item drawn unturned at `scale` pixels per canvas pixel, its
/// size `text_size(text) * scale`.
pub(super) fn draw_text(text: &TextItem, scale: f32) -> Option<Pixmap> {
    let (width, height) = text_size(text);
    let mut pixmap = Pixmap::new(
        ((width as f32 * scale).ceil() as u32).max(1),
        ((height as f32 * scale).ceil() as u32).max(1),
    )?;
    let laid = lay_out(text, scale);
    let (fg, bg) = colors(text);
    let block_left = (pixmap.width() as f32 - laid.width) / 2.0;
    let block_top = (pixmap.height() as f32 - laid.height) / 2.0;
    let font = text.font_size as f32 * scale;
    if let Some(bg) = bg
        && let Some(path) = background(&laid, (block_left, block_top), font)
    {
        // Opaque into a layer, then the layer at the colour's alpha.
        let mut layer = Pixmap::new(pixmap.width(), pixmap.height())?;
        let mut paint = Paint::default();
        paint.set_color(skia(bg.with_alpha(255)));
        paint.anti_alias = true;
        layer.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.draw_pixmap(
            0,
            0,
            layer.as_ref(),
            &PixmapPaint {
                opacity: f32::from(bg.a) / 255.0,
                ..PixmapPaint::default()
            },
            Transform::identity(),
            None,
        );
    }
    draw_glyphs(&mut pixmap, &laid, (block_left, block_top), fg);
    Some(pixmap)
}

fn draw_glyphs(pixmap: &mut Pixmap, laid: &Laid, origin: (f32, f32), color: Rgba) {
    let mut outline = PathBuilder::new();
    let mut colored: Vec<fonts::ColorGlyph> = Vec::new();
    fonts::with_font_system(|system, cache| {
        for (run, line) in laid.buffer.layout_runs().zip(&laid.lines) {
            for glyph in run.glyphs {
                let x = origin.0 + line.left + glyph.x + glyph.font_size * glyph.x_offset;
                let y = origin.1 + run.line_y - glyph.font_size * glyph.y_offset;
                let flags = glyph.cache_key_flags | CacheKeyFlags::DISABLE_HINTING;
                let (key, _, _) = CacheKey::new(
                    glyph.font_id,
                    glyph.glyph_id,
                    glyph.font_size,
                    (0.0, 0.0),
                    glyph.font_weight,
                    flags,
                );
                let color_font = fonts::is_color(system, glyph.font_id, glyph.font_weight);
                match cache.get_outline_commands(system, key) {
                    Some(commands) if !commands.is_empty() && !color_font => {
                        fonts::append(&mut outline, commands, x, y);
                    }
                    _ => {
                        if let Some(image) = cache.get_image_uncached(system, key)
                            && let Some(glyph) = fonts::color_glyph(image, x, y)
                        {
                            colored.push(glyph);
                        }
                    }
                }
            }
        }
    });
    if let Some(path) = outline.finish() {
        let mut paint = Paint::default();
        paint.set_color(skia(color));
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    for glyph in colored {
        let Some(image) = straight_to_pixmap(&glyph.rgba, glyph.width, glyph.height) else {
            continue;
        };
        pixmap.draw_pixmap(
            glyph.left.round() as i32,
            glyph.top.round() as i32,
            image.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
}

/// Straight RGBA bytes as a (premultiplied) pixmap.
pub(super) fn straight_to_pixmap(rgba: &[u8], width: u32, height: u32) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)?;
    for (target, source) in pixmap.pixels_mut().iter_mut().zip(rgba.as_chunks::<4>().0) {
        let [r, g, b, a] = *source;
        *target = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(pixmap)
}

/// The caret's spot after `chars` characters: its x, top and height in
/// canvas pixels from the item's top-left.
pub(super) fn caret_at(text: &TextItem, chars: usize) -> (f64, f64, f64) {
    let laid = lay_out(text, 1.0);
    let (width, height) = text_size(text);
    let block_left = (width as f32 - laid.width) / 2.0;
    let block_top = (height as f32 - laid.height) / 2.0;
    let byte = text
        .text
        .char_indices()
        .nth(chars)
        .map_or(text.text.len(), |(index, _)| index);
    // The paragraph the caret is in, and its offset there.
    let before = text.text.get(..byte).unwrap_or_default();
    let paragraph = before.matches('\n').count();
    let offset = before
        .rfind('\n')
        .map_or(byte, |newline| byte - newline - 1);
    let mut spot = None;
    for (run, line) in laid.buffer.layout_runs().zip(&laid.lines) {
        if run.line_i != paragraph {
            continue;
        }
        let run_start = run.glyphs.first().map_or(0, |glyph| glyph.start);
        if spot.is_some() && offset < run_start {
            break;
        }
        let x = run
            .glyphs
            .iter()
            .find(|glyph| glyph.start >= offset)
            .map_or(line.width, |glyph| glyph.x);
        spot = Some((
            f64::from(block_left + line.left + x),
            f64::from(block_top + line.top),
            f64::from(line.height),
        ));
    }
    spot.unwrap_or((
        f64::from(block_left + laid.width / 2.0),
        f64::from(block_top),
        text.font_size * f64::from(LINE_HEIGHT_FACTOR),
    ))
}
