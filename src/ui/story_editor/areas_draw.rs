//! Pictures of the story's tappable areas: the link and location pills
//! (tdesktop `editor_link_pill.cpp`, `scene_item_location.cpp`), the
//! weather pill (`scene_item_weather.cpp`) and the suggested-reaction
//! bubble (`scene_item_reaction.cpp`). Each kind has a natural size on the
//! 1080-wide canvas (tdesktop sizes them in dp at 360 dp per canvas width);
//! an item keeps that aspect and draws at its placement's scale.
#![deny(clippy::indexing_slicing)]

use super::raster::{Assets, rgba_to_pixmap, skia};
use super::text_draw::{draw_text, text_size};
use quill::story_scene::{
    Alignment, CANVAS_WIDTH, Item, ItemKind, LinkItem, LocationItem, PillStyle, ReactionId, Rgba,
    TextItem, TextStyle, Typeface, WeatherItem,
};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

/// Canvas pixels per tdesktop dp.
const DENSITY: f64 = CANVAS_WIDTH / 360.0;
/// Pill corners, of the pill's height.
const RADIUS_RATIO: f64 = 0.2;
/// The link pill's blue on white (`kFramedFg`).
const FRAMED_FG: Rgba = Rgba::rgb(0x33, 0x91, 0xd4);
/// A pill's label may take this share of the canvas width.
const MAX_LABEL_WIDTH: f64 = 0.9;
/// The weather pill's height, in dp.
const WEATHER_HEIGHT: f64 = 36.0;
/// Weather text turns black on a background brighter than this.
const WEATHER_DARK_TEXT: f64 = 0.705;

/// The pill font: 24 dp DemiBold.
fn label_text(text: &str, color: Rgba) -> TextItem {
    TextItem {
        text: text.to_owned(),
        color,
        font_size: 24.0 * DENSITY,
        style: TextStyle::Plain,
        typeface: Typeface::Default,
        align: Alignment::Center,
    }
}

/// A long label goes on two lines, split at the space nearest its middle.
fn fit_label(label: &str) -> String {
    let probe = label_text(label, Rgba::WHITE);
    if text_size(&probe).0 <= CANVAS_WIDTH * MAX_LABEL_WIDTH * 0.75 {
        return label.to_owned();
    }
    let middle = label.chars().count() / 2;
    let split = label
        .chars()
        .enumerate()
        .filter(|(_, c)| *c == ' ')
        .map(|(at, _)| at)
        .min_by_key(|at| at.abs_diff(middle));
    match split {
        Some(at) => {
            let first: String = label.chars().take(at).collect();
            let rest: String = label.chars().skip(at).collect();
            format!("{first}\n{}", rest.trim_start())
        }
        None => label.to_owned(),
    }
}

/// What a link pill says: the custom text, else the URL without its
/// scheme, upper-cased.
pub(super) fn link_label(link: &LinkItem) -> String {
    let shown = if link.name.trim().is_empty() {
        let url = link.url.trim();
        url.split_once("://").map_or(url, |(_, rest)| rest)
    } else {
        link.name.trim()
    };
    fit_label(&shown.trim_end_matches('/').to_uppercase())
}

/// What a location pill says: its title upper-cased, else the
/// coordinates in degrees, minutes and seconds.
pub(super) fn location_label(location: &LocationItem) -> String {
    let title = location.title.trim();
    if !title.is_empty() {
        return fit_label(&title.to_uppercase());
    }
    let dms = |value: f64, positive: char, negative: char| {
        let side = if value >= 0.0 { positive } else { negative };
        let value = value.abs();
        let degrees = value.trunc();
        let minutes = ((value - degrees) * 60.0).trunc();
        let seconds = ((value - degrees) * 60.0 - minutes) * 60.0;
        format!("{degrees:.0}°{minutes:.0}′{seconds:.0}″{side}")
    };
    format!(
        "{} {}",
        dms(location.lat, 'N', 'S'),
        dms(location.lon, 'E', 'W')
    )
}

/// The weather pill's text: the rounded temperature and its unit.
pub(super) fn weather_label(weather: &WeatherItem) -> String {
    if weather.fahrenheit {
        format!("{:.0}°F", weather.celsius * 9.0 / 5.0 + 32.0)
    } else {
        format!("{:.0}°C", weather.celsius)
    }
}

/// A pill's background and its text and icon colour.
fn pill_colors(style: PillStyle, framed_fg: Rgba) -> (Option<Rgba>, Rgba) {
    match style {
        PillStyle::Framed => (Some(Rgba::WHITE), framed_fg),
        PillStyle::SemiTransparent => (Some(Rgba::BLACK.with_alpha(76)), Rgba::WHITE),
        PillStyle::Opaque => (Some(Rgba::BLACK), Rgba::WHITE),
        PillStyle::Plain => (None, Rgba::WHITE),
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Link,
    Pin,
}

/// An icon pill: padding 4 / 4.33 / 7.66 / 3 dp around a 30 dp icon and
/// the label.
struct Pill {
    icon: Icon,
    label: String,
    style: PillStyle,
}

impl Pill {
    fn of(kind: &ItemKind) -> Option<Self> {
        match kind {
            ItemKind::Link(link) => Some(Self {
                icon: Icon::Link,
                label: link_label(link),
                style: link.style,
            }),
            ItemKind::Location(location) => Some(Self {
                icon: Icon::Pin,
                label: location_label(location),
                style: location.style,
            }),
            _ => None,
        }
    }

    fn size(&self) -> (f64, f64) {
        let (tw, th) = text_size(&label_text(&self.label, Rgba::WHITE));
        let icon = 30.0 * DENSITY;
        (
            (4.0 + 7.66) * DENSITY + icon + tw,
            (4.33 + 3.0) * DENSITY + icon.max(th),
        )
    }

    fn draw(&self, k: f32) -> Option<Pixmap> {
        let (w, h) = self.size();
        let mut pixmap = new_pixmap(w, h, k)?;
        let (bg, fg) = pill_colors(self.style, FRAMED_FG);
        let (pw, ph) = (pixmap.width() as f32, pixmap.height() as f32);
        if let Some(bg) = bg {
            fill_round_rect(
                &mut pixmap,
                (0.0, 0.0, pw, ph),
                ph * RADIUS_RATIO as f32,
                bg,
            );
        }
        let d = (DENSITY as f32) * k;
        let icon = 30.0 * d;
        let inner_top = 4.33 * d;
        let inner_h = ph - (4.33 + 3.0) * d;
        let icon_box = (4.0 * d, inner_top + (inner_h - icon) / 2.0, icon);
        match self.icon {
            Icon::Link => draw_link_icon(&mut pixmap, icon_box, fg),
            Icon::Pin => draw_pin_icon(&mut pixmap, icon_box, fg),
        }
        let text = draw_text(&label_text(&self.label, fg), k)?;
        let left = 4.0 * d + icon;
        let top = inner_top + (inner_h - text.height() as f32) / 2.0;
        pixmap.draw_pixmap(
            left.round() as i32,
            top.round() as i32,
            text.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        Some(pixmap)
    }
}

/// The weather pill: 36 dp high, a margin of 2/5 of it, the emoji at 2/3
/// of it, a gap of 1/5 of it, then the temperature.
fn weather_size(label: &str) -> (f64, f64) {
    let h = WEATHER_HEIGHT * DENSITY;
    let (tw, _) = text_size(&label_text(label, Rgba::WHITE));
    (h * 2.0 / 5.0 * 2.0 + h * 2.0 / 3.0 + h / 5.0 + tw, h)
}

fn draw_weather(weather: &WeatherItem, label: &str, k: f32) -> Option<Pixmap> {
    let (w, h) = weather_size(label);
    let mut pixmap = new_pixmap(w, h, k)?;
    let (pw, ph) = (pixmap.width() as f32, pixmap.height() as f32);
    fill_round_rect(
        &mut pixmap,
        (0.0, 0.0, pw, ph),
        ph * RADIUS_RATIO as f32,
        weather.color,
    );
    let fg = if weather.color.a > 128 && weather.color.brightness() > WEATHER_DARK_TEXT {
        Rgba::BLACK
    } else {
        Rgba::WHITE
    };
    let margin = ph * 2.0 / 5.0;
    let emoji_side = ph * 2.0 / 3.0;
    if let Some(emoji) =
        super::picks::emoji_pixels(&weather.emoji).and_then(|pixels| rgba_to_pixmap(&pixels))
    {
        draw_fitted(
            &mut pixmap,
            &emoji,
            (margin, (ph - emoji_side) / 2.0, emoji_side),
        );
    }
    let text = draw_text(&label_text(label, fg), k)?;
    let left = margin + emoji_side + ph / 5.0;
    pixmap.draw_pixmap(
        left.round() as i32,
        ((ph - text.height() as f32) / 2.0).round() as i32,
        text.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    Some(pixmap)
}

/// The reaction bubble: a round body with a two-circle tail to the lower
/// right, white with a soft shadow or dark glass, the reaction at 70% of
/// the body.
fn draw_reaction(
    reaction: &quill::story_scene::ReactionItem,
    assets: &Assets,
    side: f32,
) -> Option<Pixmap> {
    let size = side.ceil().max(1.0) as u32;
    let mut pixmap = Pixmap::new(size, size)?;
    let s = size as f32;
    let body = (s * 0.46, s * 0.46, s * 0.40);
    let tail = std::f32::consts::FRAC_1_SQRT_2;
    let big = (
        body.0 + s * 0.33 * tail,
        body.1 + s * 0.33 * tail,
        s * 0.132,
    );
    let small = (
        body.0 + s * 0.47 * tail,
        body.1 + s * 0.47 * tail,
        s * 0.055,
    );
    let circles = [body, big, small];
    if reaction.dark {
        for circle in circles {
            fill_circle(&mut pixmap, circle, Rgba::BLACK.with_alpha(128));
        }
    } else {
        for circle in circles {
            let shadow = (circle.0, circle.1 + s * 0.012, circle.2 + s * 0.012);
            fill_circle(&mut pixmap, shadow, Rgba::BLACK.with_alpha(40));
        }
        for circle in circles {
            fill_circle(&mut pixmap, circle, Rgba::WHITE);
        }
    }
    let picture = match &reaction.reaction {
        ReactionId::Emoji(emoji) => super::picks::emoji_pixels(emoji),
        ReactionId::Custom(id) => assets.stickers.get(id).map(|pixels| (**pixels).clone()),
    };
    if let Some(picture) = picture.and_then(|pixels| rgba_to_pixmap(&pixels)) {
        let icon = body.2 * 2.0 * 0.7;
        draw_fitted(
            &mut pixmap,
            &picture,
            (body.0 - icon / 2.0, body.1 - icon / 2.0, icon),
        );
    }
    Some(pixmap)
}

/// The item's natural size on the canvas, for the kinds this module draws:
/// the size a new item gets, and the shape every later look keeps.
pub(super) fn natural_size(kind: &ItemKind) -> Option<(f64, f64)> {
    match kind {
        ItemKind::Link(_) | ItemKind::Location(_) => Pill::of(kind).map(|pill| pill.size()),
        ItemKind::Weather(weather) => Some(weather_size(&weather_label(weather))),
        ItemKind::Reaction(_) => {
            let side = (CANVAS_WIDTH / 3.0).min(quill::story_scene::geometry::default_item_width());
            Some((side, side))
        }
        _ => None,
    }
}

/// The item drawn unturned at `scale` pixels per canvas pixel.
pub(super) fn draw(item: &Item, assets: &Assets, scale: f32) -> Option<Pixmap> {
    let k = scale * item.placement.scale as f32;
    match &item.kind {
        ItemKind::Link(_) | ItemKind::Location(_) => {
            let pill = Pill::of(&item.kind)?;
            let (natural_w, _) = pill.size();
            pill.draw(k * (item.placement.width / natural_w) as f32)
        }
        ItemKind::Weather(weather) => {
            let label = weather_label(weather);
            let (natural_w, _) = weather_size(&label);
            draw_weather(
                weather,
                &label,
                k * (item.placement.width / natural_w) as f32,
            )
        }
        ItemKind::Reaction(reaction) => {
            draw_reaction(reaction, assets, (item.placement.width as f32) * k)
        }
        _ => None,
    }
}

fn new_pixmap(w: f64, h: f64, k: f32) -> Option<Pixmap> {
    Pixmap::new(
        ((w as f32 * k).ceil() as u32).max(1),
        ((h as f32 * k).ceil() as u32).max(1),
    )
}

fn color_paint(color: Rgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(skia(color));
    paint.anti_alias = true;
    paint
}

/// `rect` is left, top, right, bottom.
fn fill_round_rect(pixmap: &mut Pixmap, rect: (f32, f32, f32, f32), radius: f32, color: Rgba) {
    let mut path = PathBuilder::new();
    super::text_draw::push_rounded(&mut path, rect.0, rect.1, rect.2, rect.3, radius);
    if let Some(path) = path.finish() {
        pixmap.fill_path(
            &path,
            &color_paint(color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn fill_circle(pixmap: &mut Pixmap, (x, y, r): (f32, f32, f32), color: Rgba) {
    if let Some(path) = PathBuilder::from_circle(x, y, r.max(0.1)) {
        pixmap.fill_path(
            &path,
            &color_paint(color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// `picture` scaled into the square at (x, y) of `side`.
fn draw_fitted(target: &mut Pixmap, picture: &Pixmap, (x, y, side): (f32, f32, f32)) {
    let fit = side / (picture.width().max(picture.height()).max(1) as f32);
    let dx = x + (side - picture.width() as f32 * fit) / 2.0;
    let dy = y + (side - picture.height() as f32 * fit) / 2.0;
    target.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..PixmapPaint::default()
        },
        Transform::from_row(fit, 0.0, 0.0, fit, dx, dy),
        None,
    );
}

fn icon_stroke(side: f32) -> Stroke {
    Stroke {
        width: side * 0.09,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// Two linked rounded links, turned 45 degrees.
fn draw_link_icon(pixmap: &mut Pixmap, (x, y, side): (f32, f32, f32), color: Rgba) {
    let mut path = PathBuilder::new();
    let (cx, cy) = (x + side / 2.0, y + side / 2.0);
    let (w, h) = (side * 0.42, side * 0.24);
    for offset in [-0.13_f32, 0.13] {
        let left = cx - w / 2.0 + offset * side;
        let top = cy - h / 2.0;
        super::text_draw::push_rounded(&mut path, left, top, left + w, top + h, h / 2.0);
    }
    if let Some(path) = path.finish() {
        let turn = Transform::from_rotate_at(-45.0, cx, cy);
        pixmap.stroke_path(&path, &color_paint(color), &icon_stroke(side), turn, None);
    }
}

/// A map pin: a round head drawn to a point, with a hole.
fn draw_pin_icon(pixmap: &mut Pixmap, (x, y, side): (f32, f32, f32), color: Rgba) {
    let (cx, cy) = (x + side / 2.0, y + side * 0.40);
    let r = side * 0.27;
    let tip = y + side * 0.90;
    let mut path = PathBuilder::new();
    path.move_to(cx, tip);
    path.cubic_to(
        cx - r * 0.55,
        tip - r * 0.9,
        cx - r,
        cy + r * 0.6,
        cx - r,
        cy,
    );
    path.cubic_to(cx - r, cy - r * 0.56, cx - r * 0.56, cy - r, cx, cy - r);
    path.cubic_to(cx + r * 0.56, cy - r, cx + r, cy - r * 0.56, cx + r, cy);
    path.cubic_to(cx + r, cy + r * 0.6, cx + r * 0.55, tip - r * 0.9, cx, tip);
    path.close();
    path.push_circle(cx, cy, r * 0.38);
    if let Some(path) = path.finish() {
        pixmap.fill_path(
            &path,
            &color_paint(color),
            FillRule::EvenOdd,
            Transform::identity(),
            None,
        );
    }
}
