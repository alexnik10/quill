//! A reposted channel post drawn as a message bubble for the story
//! (tdesktop's `ItemMessage`, which renders the real history view): the
//! post's picture on top, the channel's name, the text cut to fit, and
//! the views and time in the corner, day or night.
#![deny(clippy::indexing_slicing)]

use super::raster::{pixmap_to_rgba, rgba_to_pixmap, skia};
use super::text_draw::{Paragraph, push_rounded};
use image::RgbaImage;
use quill::story_scene::{CANVAS_HEIGHT, CANVAS_WIDTH, Rgba};
use tiny_skia::{
    FillRule, FilterQuality, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Transform,
};

/// The chat's metrics, scaled the way tdesktop scales the message: the
/// canvas is 600 chat pixels wide.
const K: f32 = (CANVAS_WIDTH / 600.0) as f32;
/// At most 88 % of the canvas wide and 70 % high.
const MAX_HEIGHT: f32 = (CANVAS_HEIGHT * 0.7) as f32;
const BUBBLE_WIDTH: f32 = 430.0 * K;
const MIN_WIDTH: f32 = 200.0 * K;
const PAD: f32 = 12.0 * K;
const RADIUS: f32 = 16.0 * K;
const NAME_SIZE: f32 = 14.0 * K;
const TEXT_SIZE: f32 = 14.0 * K;
const FOOTER_SIZE: f32 = 11.0 * K;
const GAP: f32 = 4.0 * K;

/// What the card shows.
pub(super) struct PostCard {
    pub(super) channel: String,
    pub(super) text: String,
    /// Views and time, as the bubble's corner shows them.
    pub(super) footer: String,
    pub(super) photo: Option<RgbaImage>,
    pub(super) dark: bool,
}

struct Look {
    bubble: Rgba,
    name: Rgba,
    text: Rgba,
    footer: Rgba,
}

fn look(dark: bool) -> Look {
    if dark {
        Look {
            bubble: Rgba::rgb(0x18, 0x25, 0x33),
            name: Rgba::rgb(0x5e, 0xb5, 0xf7),
            text: Rgba::WHITE,
            footer: Rgba::rgb(0x6d, 0x7f, 0x8f),
        }
    } else {
        Look {
            bubble: Rgba::WHITE,
            name: Rgba::rgb(0x16, 0x8a, 0xcd),
            text: Rgba::BLACK,
            footer: Rgba::rgb(0xa0, 0xac, 0xb6),
        }
    }
}

/// The card, one canvas pixel to a pixel.
pub(super) fn draw_card(card: &PostCard) -> Option<RgbaImage> {
    let look = look(card.dark);
    let inner_max = BUBBLE_WIDTH - 2.0 * PAD;
    let name = Paragraph::lay_out(&card.channel, NAME_SIZE, true, inner_max, 1);
    let footer = Paragraph::lay_out(&card.footer, FOOTER_SIZE, false, inner_max, 1);
    let width = match &card.photo {
        Some(_) => BUBBLE_WIDTH,
        None => {
            let text = Paragraph::lay_out(&card.text, TEXT_SIZE, false, inner_max, 64);
            (text.size().0.max(name.size().0).max(footer.size().0) + 2.0 * PAD)
                .clamp(MIN_WIDTH, BUBBLE_WIDTH)
        }
    };
    let photo_height = card.photo.as_ref().map_or(0.0, |photo| {
        let aspect = photo.height() as f32 / photo.width().max(1) as f32;
        (width * aspect).clamp(width * 0.5, width * 1.25)
    });
    let fixed = photo_height + 2.0 * PAD + name.size().1 + GAP + GAP + footer.size().1;
    let line = TEXT_SIZE * 1.22;
    let max_lines = (((MAX_HEIGHT - fixed) / line).floor().max(0.0)) as usize;
    let text = Paragraph::lay_out(&card.text, TEXT_SIZE, false, width - 2.0 * PAD, max_lines);
    let text_height = if card.text.is_empty() {
        0.0
    } else {
        text.size().1 + GAP
    };
    let height = (fixed + text_height).min(MAX_HEIGHT);
    let mut pixmap = Pixmap::new(width.ceil() as u32, height.ceil() as u32)?;
    let mut shape = PathBuilder::new();
    push_rounded(&mut shape, 0.0, 0.0, width, height, RADIUS);
    let shape = shape.finish()?;
    let mut paint = Paint::default();
    paint.set_color(skia(look.bubble));
    paint.anti_alias = true;
    pixmap.fill_path(
        &shape,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    if let Some(photo) = card.photo.as_ref().and_then(rgba_to_pixmap) {
        let mut mask = Mask::new(pixmap.width(), pixmap.height())?;
        mask.fill_path(&shape, FillRule::Winding, true, Transform::identity());
        // Cover the photo's box, centred.
        let (pw, ph) = (photo.width() as f32, photo.height() as f32);
        let fill = (width / pw).max(photo_height / ph);
        let (dx, dy) = ((width - pw * fill) / 2.0, (photo_height - ph * fill) / 2.0);
        let mut clip = Mask::new(pixmap.width(), pixmap.height())?;
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, width, photo_height) {
            clip.fill_path(
                &PathBuilder::from_rect(rect),
                FillRule::Winding,
                false,
                Transform::identity(),
            );
        }
        let mut layer = Pixmap::new(pixmap.width(), pixmap.height())?;
        layer.draw_pixmap(
            0,
            0,
            photo.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..PixmapPaint::default()
            },
            Transform::from_translate(dx, dy).pre_scale(fill, fill),
            Some(&clip),
        );
        pixmap.draw_pixmap(
            0,
            0,
            layer.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            Some(&mask),
        );
    }
    let mut y = photo_height + PAD;
    name.draw(&mut pixmap, (PAD, y), look.name);
    y += name.size().1 + GAP;
    if !card.text.is_empty() {
        text.draw(&mut pixmap, (PAD, y), look.text);
    }
    let footer_at = (
        width - PAD - footer.size().0,
        height - PAD - footer.size().1,
    );
    footer.draw(&mut pixmap, footer_at, look.footer);
    pixmap_to_rgba(&pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn card(text: &str, photo: Option<RgbaImage>) -> PostCard {
        PostCard {
            channel: "Quill News".into(),
            text: text.into(),
            footer: "1.2K · 12:30".into(),
            photo,
            dark: false,
        }
    }

    #[test]
    fn a_long_post_is_cut_to_fit_the_story() {
        let long = "word ".repeat(4_000);
        let drawn = draw_card(&card(&long, None)).expect("drawn");
        assert!(drawn.height() as f32 <= MAX_HEIGHT + 1.0);
        assert!(drawn.width() as f32 <= BUBBLE_WIDTH + 1.0);
    }

    #[test]
    fn a_post_with_a_picture_is_as_wide_as_the_bubble() {
        let photo = RgbaImage::from_pixel(400, 300, image::Rgba([200, 30, 30, 255]));
        let drawn = draw_card(&card("Hi", Some(photo))).expect("drawn");
        assert_eq!(drawn.width(), BUBBLE_WIDTH.ceil() as u32);
        // The picture fills the top, under the rounded corner.
        let pixel = drawn.get_pixel_checked(drawn.width() / 2, 20).map(|p| p.0);
        assert_eq!(pixel, Some([200, 30, 30, 255]));
    }
}
