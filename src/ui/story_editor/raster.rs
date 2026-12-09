//! Item pixels for the story editor. One drawing path serves the screen
//! and the posted picture: an item's content is drawn unturned
//! (`content`), then placed with its turn, flip and size into any target
//! (`draw_placed`). GPUI cannot turn a bitmap, so the screen gets each item
//! as an upright image of its turned box (`display_image`), cached until
//! the item's look or turn changes; moving an item only moves the image.
#![deny(clippy::indexing_slicing)]

use super::text_draw::{draw_text, push_rounded, straight_to_pixmap};
use crate::ui::owned_image::OwnedImage;
use gpui_kit::RenderImage;
use image::RgbaImage;
use quill::story_scene::geometry::bounding_box;
use quill::story_scene::{
    EntryNumber, Item, ItemKind, Placement, Rect, Rgba, SceneFile, ShapeItem, ShapeKind,
};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{
    Color, FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    Stroke, Transform,
};

/// A GIF's or round video's frames, cut small for the editor to loop
/// (the post uses the clip itself).
pub(super) struct LoopFrames {
    pub(super) frames: Vec<Arc<RgbaImage>>,
    pub(super) frame_ms: i64,
}

/// Pixels the scene's items draw from: pictures and strokes by file,
/// stickers by document, clips by file with the loop clock. Strokes and
/// emoji made in this editor are kept here until a draft or the post
/// writes them out.
#[derive(Default, Clone)]
pub(super) struct Assets {
    pub(super) files: HashMap<SceneFile, Arc<RgbaImage>>,
    pub(super) stickers: HashMap<i64, Arc<RgbaImage>>,
    pub(super) clips: HashMap<SceneFile, Arc<LoopFrames>>,
    /// Reposted posts' cards, by chat and message.
    pub(super) posts: HashMap<(i64, i64), Arc<RgbaImage>>,
    /// Where the loops are, in ms since the editor opened.
    pub(super) clock_ms: i64,
}

impl Assets {
    /// The frame a clip item shows now, by index.
    pub(super) fn clip_frame(&self, item: &Item) -> Option<(usize, &RgbaImage)> {
        let ItemKind::Video(video) = &item.kind else {
            return None;
        };
        let clip = self.clips.get(&video.file)?;
        let count = clip.frames.len().max(1) as i64;
        let index = (self.clock_ms / clip.frame_ms.max(1)).rem_euclid(count) as usize;
        clip.frames.get(index).map(|frame| (index, &**frame))
    }

    fn picture(&self, item: &Item) -> Option<&RgbaImage> {
        match &item.kind {
            ItemKind::Image(image) => self.files.get(&image.file).map(|image| &**image),
            ItemKind::Line(line) => self.files.get(&line.file).map(|image| &**image),
            ItemKind::Sticker(sticker) => self
                .stickers
                .get(&sticker.document_id)
                .map(|image| &**image),
            ItemKind::Video(video) => self
                .clip_frame(item)
                .map(|(_, frame)| frame)
                .or_else(|| self.files.get(&video.file).map(|image| &**image)),
            ItemKind::Message(message) => self
                .posts
                .get(&(message.chat_id, message.message_id))
                .map(|image| &**image),
            _ => None,
        }
    }
}

pub(super) fn skia(color: Rgba) -> Color {
    Color::from_rgba8(color.r, color.g, color.b, color.a)
}

pub(super) fn rgba_to_pixmap(image: &RgbaImage) -> Option<Pixmap> {
    straight_to_pixmap(image.as_raw(), image.width(), image.height())
}

/// A pixmap as straight RGBA.
pub(super) fn pixmap_to_rgba(pixmap: &Pixmap) -> Option<RgbaImage> {
    let mut bytes = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        bytes.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
    }
    RgbaImage::from_raw(pixmap.width(), pixmap.height(), bytes)
}

/// A pixmap as GPUI's straight BGRA image.
pub(super) fn pixmap_to_render(pixmap: &Pixmap) -> Option<Arc<RenderImage>> {
    let mut bytes = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        bytes.extend_from_slice(&[color.blue(), color.green(), color.red(), color.alpha()]);
    }
    let frame = RgbaImage::from_raw(pixmap.width(), pixmap.height(), bytes)?;
    Some(Arc::new(RenderImage::new(SmallVec::from_buf([
        image::Frame::new(frame),
    ]))))
}

/// The shape drawn into `w` x `h` pixels (tdesktop `scene_item_shape.cpp`).
fn draw_shape(shape: &ShapeItem, w: f32, h: f32, scale: f32) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32)?;
    let stroke = (shape.stroke as f32 * scale).max(1.0);
    let inset = stroke;
    let (left, top) = (inset, inset);
    let (right, bottom) = ((w - inset).max(left + 1.0), (h - inset).max(top + 1.0));
    let (bw, bh) = (right - left, bottom - top);
    let mut paint = Paint::default();
    paint.set_color(skia(shape.color));
    paint.anti_alias = true;
    let line = Stroke {
        width: stroke,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let mut path = PathBuilder::new();
    match shape.shape {
        ShapeKind::Circle => {
            if let Some(oval) = tiny_skia::Rect::from_ltrb(left, top, right, bottom) {
                path.push_oval(oval);
            }
        }
        ShapeKind::Rectangle => {
            push_rounded(
                &mut path,
                left,
                top,
                right,
                bottom,
                0.234 * bw.min(bh) / 2.0,
            );
        }
        ShapeKind::Star => {
            // A regular star of outer radius R spans 1.902113 R across and
            // 1.809017 R down, its centre R below the top point.
            let rx = bw / 1.902_113;
            let ry = bh / 1.809_017;
            let (cx, cy) = (left + bw / 2.0, top + ry);
            for index in 0..10 {
                let angle =
                    std::f32::consts::PI * (index as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
                let ratio = if index % 2 == 0 { 1.0 } else { 0.4316 };
                let x = cx + angle.cos() * rx * ratio;
                let y = cy + angle.sin() * ry * ratio;
                if index == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            path.close();
        }
        ShapeKind::Bubble => {
            let body_bottom = top + bh * (2.0 / 2.25);
            let body_h = body_bottom - top;
            push_rounded(
                &mut path,
                left,
                top,
                right,
                body_bottom,
                bw.min(body_h) * 0.3,
            );
            let base_half = bw.min(body_h) / 4.0;
            let direction = 1.0;
            let tip_x = left + bw / 2.0 + direction * 0.75 * bw / 2.0;
            let base_x = left + bw / 2.0 + direction * 0.4 * bw / 2.0;
            path.move_to(base_x - base_half, body_bottom - 1.0);
            path.line_to(tip_x, bottom);
            path.line_to(base_x + base_half, body_bottom - 1.0);
            path.close();
        }
        ShapeKind::Arrow => {
            let mid_y = top + bh / 2.0;
            let bend = shape.bend as f32 * 0.35 * bw;
            let head = (0.16 * bw).max(2.5 * stroke);
            let end_x = right - head * 0.5;
            let mut shaft = PathBuilder::new();
            shaft.move_to(left, mid_y);
            shaft.quad_to(left + bw / 2.0, mid_y + bend * 2.0, end_x, mid_y);
            if let Some(shaft) = shaft.finish() {
                pixmap.stroke_path(&shaft, &paint, &line, Transform::identity(), None);
            }
            // The head points along the curve's last tangent.
            let (dx, dy) = (end_x - (left + bw / 2.0), mid_y - (mid_y + bend * 2.0));
            let angle = dy.atan2(dx);
            let spread = 30f32.to_radians();
            let tip = (right, mid_y + (right - end_x) * angle.tan());
            path.move_to(tip.0, tip.1);
            path.line_to(
                tip.0 - head * (angle - spread).cos(),
                tip.1 - head * (angle - spread).sin(),
            );
            path.line_to(
                tip.0 - head * (angle + spread).cos(),
                tip.1 - head * (angle + spread).sin(),
            );
            path.close();
            if let Some(head) = path.finish() {
                pixmap.fill_path(
                    &head,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            return Some(pixmap);
        }
    }
    let path = path.finish()?;
    if shape.fill {
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    } else {
        pixmap.stroke_path(&path, &paint, &line, Transform::identity(), None);
    }
    Some(pixmap)
}

/// The item's content, unturned and unflipped, `scale` pixels per canvas
/// pixel. Kinds the second pull request draws (pills, weather, reactions,
/// messages) come back `None` until then.
pub(super) fn content(item: &Item, assets: &Assets, scale: f32) -> Option<Pixmap> {
    let (w, h) = item.placement.size();
    let (w, h) = (w as f32 * scale, h as f32 * scale);
    match &item.kind {
        ItemKind::Text(text) => draw_text(text, scale * item.placement.scale as f32),
        ItemKind::Shape(shape) => draw_shape(shape, w, h, scale),
        ItemKind::Video(video) if video.round => round_cut(&rgba_to_pixmap(assets.picture(item)?)?),
        ItemKind::Image(_)
        | ItemKind::Line(_)
        | ItemKind::Sticker(_)
        | ItemKind::Video(_)
        | ItemKind::Message(_) => rgba_to_pixmap(assets.picture(item)?),
        ItemKind::Link(_)
        | ItemKind::Location(_)
        | ItemKind::Weather(_)
        | ItemKind::Reaction(_) => super::areas_draw::draw(item, assets, scale),
    }
}

/// A round video's frame: the middle square cut to a circle.
fn round_cut(frame: &Pixmap) -> Option<Pixmap> {
    let side = frame.width().min(frame.height()).max(1);
    let mut round = Pixmap::new(side, side)?;
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(
            frame.as_ref(),
            tiny_skia::SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.0,
            Transform::from_translate(
                -((frame.width() - side) as f32) / 2.0,
                -((frame.height() - side) as f32) / 2.0,
            ),
        ),
        anti_alias: true,
        ..tiny_skia::Paint::default()
    };
    let r = side as f32 / 2.0;
    let circle = PathBuilder::from_circle(r, r, r)?;
    round.fill_path(
        &circle,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Some(round)
}

/// Draw `content` placed as `p` into `target`, where `to_target` maps
/// canvas pixels to target pixels.
pub(super) fn draw_placed(
    target: &mut Pixmap,
    content: &Pixmap,
    p: &Placement,
    to_target: Transform,
    opacity: f32,
) {
    let (w, h) = p.size();
    let (cw, ch) = (content.width() as f32, content.height() as f32);
    let flip = if p.flipped { -1.0 } else { 1.0 };
    let transform = to_target
        .pre_translate(p.x as f32, p.y as f32)
        .pre_rotate(p.rotation as f32)
        .pre_scale(flip, 1.0)
        .pre_translate(-w as f32 / 2.0, -h as f32 / 2.0)
        .pre_scale(w as f32 / cw.max(1.0), h as f32 / ch.max(1.0));
    target.draw_pixmap(
        0,
        0,
        content.as_ref(),
        &PixmapPaint {
            opacity,
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        },
        transform,
        None,
    );
}

/// The screen copy of an item: an upright image of its turned box, and
/// where that box is on the canvas.
pub(super) struct Display {
    pub(super) image: Arc<RenderImage>,
    pub(super) bounds: Rect,
}

fn display_image(item: &Item, assets: &Assets, scale: f32) -> Option<Display> {
    let bounds = bounding_box(&item.placement);
    let content = content(item, assets, scale)?;
    let mut target = Pixmap::new(
        ((bounds.w as f32 * scale).ceil() as u32).max(1),
        ((bounds.h as f32 * scale).ceil() as u32).max(1),
    )?;
    let to_target =
        Transform::from_scale(scale, scale).pre_translate(-bounds.x as f32, -bounds.y as f32);
    draw_placed(&mut target, &content, &item.placement, to_target, 1.0);
    Some(Display {
        image: pixmap_to_render(&target)?,
        bounds,
    })
}

/// What a cached screen copy was drawn from: the item with its position
/// and stacking left out (moving never redraws), and the scale.
#[derive(PartialEq)]
struct Look {
    item: Item,
    scale_bits: u32,
    /// A clip's frame.
    frame: usize,
}

impl Look {
    fn of(item: &Item, scale: f32, assets: &Assets) -> Self {
        let mut item = item.clone();
        item.placement.x = 0.0;
        item.placement.y = 0.0;
        item.placement.z = 0.0;
        let frame = assets.clip_frame(&item).map_or(0, |(index, _)| index);
        Self {
            item,
            scale_bits: scale.to_bits(),
            frame,
        }
    }
}

/// The screen copies, per entry.
#[derive(Default)]
pub(super) struct DisplayCache {
    entries: HashMap<EntryNumber, (Look, OwnedImage, (f64, f64, f64, f64))>,
}

impl DisplayCache {
    /// The item's screen copy at `scale`, drawn again only when its look
    /// changed; its bounds follow the item's current position.
    pub(super) fn get(
        &mut self,
        number: EntryNumber,
        item: &Item,
        assets: &Assets,
        scale: f32,
    ) -> Option<Display> {
        let look = Look::of(item, scale, assets);
        if let Some((cached, image, (dx, dy, w, h))) = self.entries.get(&number)
            && *cached == look
        {
            return Some(Display {
                image: (**image).clone(),
                bounds: Rect {
                    x: item.placement.x + dx,
                    y: item.placement.y + dy,
                    w: *w,
                    h: *h,
                },
            });
        }
        let display = display_image(item, assets, scale)?;
        let offset = (
            display.bounds.x - item.placement.x,
            display.bounds.y - item.placement.y,
            display.bounds.w,
            display.bounds.h,
        );
        self.entries.insert(
            number,
            (look, OwnedImage::new(display.image.clone()), offset),
        );
        Some(display)
    }

    /// Forget copies of entries no longer on the canvas.
    pub(super) fn retain(&mut self, alive: &[EntryNumber]) {
        self.entries.retain(|number, _| alive.contains(number));
    }
}
