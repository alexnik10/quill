//! A chat theme's outgoing bubbles (tdesktop `ChatTheme::adjustPalette`
//! and `PrepareBubblesBackground`).
//!
//! An emoji theme's `outgoing_message_fill` gives one to four colors. One
//! color fills every outgoing bubble. Several make tdesktop's bubble
//! gradient: a vertical gradient laid over the whole message area, which
//! each bubble shows the slice of where it sits, so bubbles shift color as
//! they scroll. Here each bubble paints that slice as a two-stop gradient
//! from the area's color at its top edge to the one at its bottom edge.
//! Without a fill the theme's outgoing accent (else its accent) fills the
//! bubbles, as before.
#![deny(clippy::indexing_slicing)]

use super::chat_theme::accent_strong;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::style::{BubbleShadow, TailSize};
use quill::telegram::envelope::ThemeSettings;
use quill::wallpaper_raster::vertical_color_at;
use std::cell::Cell;

thread_local! {
    /// The message area of the history being painted and the window it is
    /// in (the wallpaper layer reports it before the rows paint). Windows
    /// paint one after another, so a bubble only trusts an area its own
    /// window reported.
    static HISTORY_AREA: Cell<Option<(WindowId, Bounds<Pixels>)>> = const { Cell::new(None) };
}

/// Record the message area for this frame's bubbles.
pub(super) fn note_history_area(bounds: Bounds<Pixels>, window: &Window) {
    let id = window.window_handle().window_id();
    HISTORY_AREA.with(|area| area.set(Some((id, bounds))));
}

/// A window's frame starts: the area the last frame's history reported
/// (in this window or another) is gone, so bubbles outside a history (the
/// Appearance preview, a window with no chat) never take its slice. A
/// history reports its area again in this frame's prepaint, before its
/// rows paint.
pub(in crate::ui) fn forget_history_area() {
    HISTORY_AREA.with(|area| area.set(None));
}

/// The message area `window`'s history reported, if it did.
fn history_area_of(window: &Window) -> Option<Bounds<Pixels>> {
    area_for(
        HISTORY_AREA.with(Cell::get),
        window.window_handle().window_id(),
    )
}

fn area_for(noted: Option<(WindowId, Bounds<Pixels>)>, window: WindowId) -> Option<Bounds<Pixels>> {
    noted.and_then(|(owner, bounds)| (owner == window).then_some(bounds))
}

/// Fill of outgoing bubbles from a chat theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct OutgoingFill {
    colors: [u32; 4],
    count: u8,
    /// Night palette: white text on the bubbles; day: black.
    dark: bool,
    /// Explicit text color when an app theme supplies one (e.g. `windowFg`).
    text_override: Option<u32>,
    /// The theme's `outgoing_message_accent_color`.
    accent: Option<u32>,
}

impl OutgoingFill {
    /// From the theme half for the current light or dark mode.
    pub(crate) fn from_theme(settings: &ThemeSettings, dark: bool) -> Self {
        let list = settings
            .outgoing_fill
            .as_ref()
            .map(|fill| fill.colors())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| {
                vec![
                    settings
                        .outgoing_accent_color
                        .unwrap_or(settings.accent_color),
                ]
            });
        Self {
            accent: settings.outgoing_accent_color,
            ..Self::from_colors(&list, dark)
        }
    }

    /// Up to four 0xRRGGBB colors, top to bottom.
    pub(crate) fn from_colors(list: &[u32], dark: bool) -> Self {
        let mut colors = [0u32; 4];
        let count = list.len().min(4);
        for (slot, color) in colors.iter_mut().zip(list) {
            *slot = *color;
        }
        Self {
            colors,
            count: count.max(1) as u8,
            dark,
            text_override: None,
            accent: None,
        }
    }

    /// The hue controls take on this fill (see [`Self::tone`]).
    pub(crate) fn with_tone(mut self, rgb: u32) -> Self {
        self.accent = Some(rgb);
        self
    }

    /// Override the bubble text color (for example, an app theme's `windowFg`).
    pub(crate) fn with_text_rgb(mut self, text_rgb: Option<u32>) -> Self {
        self.text_override = text_rgb;
        self
    }

    pub(crate) fn colors(&self) -> &[u32] {
        self.colors
            .get(..self.count as usize)
            .unwrap_or(&self.colors)
    }

    /// One color for the whole fill (the mean).
    pub(crate) fn solid(&self) -> u32 {
        let colors = self.colors();
        let n = colors.len() as u32;
        let channel = |shift: u32| colors.iter().map(|c| (c >> shift) & 0xff).sum::<u32>() / n;
        (channel(16) << 16) | (channel(8) << 8) | channel(0)
    }

    /// The hue of the bubble's controls: the theme's accent for them,
    /// else the fill's own.
    pub(crate) fn tone(&self) -> u32 {
        self.accent.unwrap_or_else(|| self.solid())
    }

    pub(crate) fn is_gradient(&self) -> bool {
        self.count > 1
    }

    /// The fill's color `t` (0 top, 1 bottom) down the message area.
    pub(crate) fn color_at(&self, t: f32) -> u32 {
        vertical_color_at(self.colors(), t)
    }

    /// Text on these bubbles (tdesktop `historyTextOutFg`): the app theme's
    /// readable foreground when supplied, else black on day themes and white on
    /// night ones.
    pub(crate) fn text_rgb(&self) -> u32 {
        self.text_override
            .unwrap_or(if self.dark { 0xffffff } else { 0x000000 })
    }

    pub(crate) fn text(&self) -> Hsla {
        rgb(self.text_rgb()).into()
    }
}

/// The background of outgoing bubbles: the theme's fill, else the accent.
pub(crate) fn outgoing_bubble_color(fill: Option<OutgoingFill>) -> Rgba {
    fill.map_or_else(accent_strong, |f| rgb(f.solid()))
}

/// Where a bubble from `top` to `bottom` sits in `area`, as 0-1 fractions.
pub(crate) fn slice_of(area: Bounds<Pixels>, top: Pixels, bottom: Pixels) -> (f32, f32) {
    let height = f32::from(area.size.height);
    if height <= 0.0 {
        return (0.0, 1.0);
    }
    let at = |y: Pixels| (f32::from(y - area.origin.y) / height).clamp(0.0, 1.0);
    (at(top), at(bottom))
}

/// The gradient a bubble paints over its solid fill when the theme has
/// several outgoing colors; `None` for a single color. `radii` are the
/// bubble's own corners.
pub(crate) fn gradient_layer(fill: OutgoingFill, radii: Corners<Pixels>) -> Option<AnyElement> {
    if !fill.is_gradient() {
        return None;
    }
    Some(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let area = history_area_of(window).unwrap_or(bounds);
                let (top, bottom) = slice_of(area, bounds.top(), bounds.bottom());
                window.paint_quad(
                    gpui_kit::fill(
                        bounds,
                        linear_gradient(
                            180.,
                            linear_color_stop(rgb(fill.color_at(top)), 0.),
                            linear_color_stop(rgb(fill.color_at(bottom)), 1.),
                        ),
                    )
                    .corner_radii(radii),
                );
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

/// What fills a tail: its bubble's own fill.
#[derive(Clone, Copy)]
pub(crate) enum TailFill {
    Plain(Hsla),
    /// The slice of the gradient beside the tail.
    Slice(OutgoingFill),
}

/// The soft line below a bubble: the bubble's own shape moved down, and
/// blurred, so that a faint edge shows beside it too.
pub(crate) fn shadow(shadow: BubbleShadow) -> Vec<BoxShadow> {
    let reach = px(shadow.size / 2.);
    vec![BoxShadow {
        color: black().opacity(shadow.strength),
        offset: point(px(0.), reach),
        blur_radius: reach,
        spread_radius: px(0.),
        inset: false,
    }]
}

/// The control point of a tail's curve, from its top at the bubble (0, 0) to
/// its tip (1, 1).
const TAIL_BEND: (f32, f32) = (0.15, 0.75);
/// How many boxes over each other make the shape a tail's shadow has.
const TAIL_SLABS: u8 = 4;

/// How far out a tail reaches at `down` (0 at its top, 1 at its bottom), as
/// a part of its width.
fn tail_reach(down: f32) -> f32 {
    // The curve is y = 2by·t(1-t) + t², solved for t.
    let (bend_x, bend_y) = TAIL_BEND;
    let square = 1. - 2. * bend_y;
    let t = ((bend_y * bend_y + square * down).max(0.).sqrt() - bend_y) / square;
    2. * bend_x * t * (1. - t) + t * t
}

/// The shadow of a tail beside the bubble's side at `side`, which goes on
/// where the bubble's own shadow ends. Blurring is a sum: two boxes that
/// meet have together the shadow of the one shape they make. So the tail is a
/// few boxes with the bubble's blur, and the two shadows become one, with no
/// edge where they meet. They are painted after the bubble, so they are kept
/// off it.
fn tail_shadow(
    side: Pixels,
    bottom: Pixels,
    size: TailSize,
    right: bool,
    shade: BubbleShadow,
    window: &mut Window,
) {
    // The bubble's shadow ends on the outer edge of its last device pixel.
    let scale = window.scale_factor();
    let device = |value: f32| px(value / scale);
    let side_on = f32::from(side) * scale;
    let side = device(if right {
        (side_on - 0.01).ceil()
    } else {
        (side_on + 0.01).floor()
    });
    // Moved by whole device pixels, up as the bubble's own shadow ends: by a
    // part of one, two boxes that meet would both cover the row between them.
    let mut soft = shadow(shade);
    for soft in &mut soft {
        soft.offset.y = device((f32::from(soft.offset.y) * scale - 0.01).ceil());
    }
    let spread = px(shade.size * 2.);
    let out = px(size.width) + spread;
    let span = |from: Pixels, to: Pixels, top: Pixels, end: Pixels| {
        Bounds::from_corners(point(from.min(to), top), point(from.max(to), end))
    };
    let outward = |by: Pixels| if right { side + by } else { side - by };
    let height = px(size.height);
    // Beside the bubble, and under it.
    let around = [
        span(
            side,
            outward(out),
            bottom - height - spread,
            bottom + spread,
        ),
        span(outward(-spread), side, bottom, bottom + spread),
    ];
    let line = |slab: u8| {
        let up = 1. - f32::from(slab) / f32::from(TAIL_SLABS);
        window.pixel_snap(bottom - height * up)
    };
    let slabs: Vec<Bounds<Pixels>> = (0..TAIL_SLABS)
        .map(|slab| {
            let down = (f32::from(slab) + 0.5) / f32::from(TAIL_SLABS);
            let reach = window.pixel_snap(px(size.width * tail_reach(down)));
            span(side, outward(reach), line(slab), line(slab + 1))
        })
        .collect();
    for mask in around {
        window.with_content_mask(Some(ContentMask::rect(mask)), |window| {
            for slab in &slabs {
                window.paint_drop_shadows(*slab, Corners::default(), &soft);
            }
        });
    }
}

/// A bubble's tail, outside its lower corner on the side it hangs on. It has
/// no hitbox and takes no room: the row stays as high as its bubble.
pub(crate) fn tail(
    row: u64,
    size: TailSize,
    right: bool,
    fill: TailFill,
    shadow: Option<BubbleShadow>,
) -> impl IntoElement {
    let (width, height) = (px(size.width), px(size.height));
    let drawn = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // On the bubble's own edge as it is painted, so nothing shows
            // between the two and nothing is painted twice.
            let edge = window.pixel_snap(if right { bounds.left() } else { bounds.right() });
            let bottom = window.pixel_snap(bounds.bottom());
            let top = bottom - height;
            let tip = if right { edge + width } else { edge - width };
            let at = |x: f32, y: f32| point(edge + (tip - edge) * x, top + height * y);
            if let Some(shadow) = shadow {
                let side = if right { bounds.left() } else { bounds.right() };
                tail_shadow(side, bottom, size, right, shadow, window);
            }
            let mut path = PathBuilder::fill();
            path.move_to(at(0., 0.));
            path.curve_to(at(1., 1.), at(TAIL_BEND.0, TAIL_BEND.1));
            path.line_to(at(0., 1.));
            path.close();
            let Ok(path) = path.build() else {
                return;
            };
            let fill: Background = match fill {
                TailFill::Plain(color) => color.into(),
                TailFill::Slice(fill) => {
                    let area = history_area_of(window).unwrap_or(bounds);
                    let (from, to) = slice_of(area, top, bottom);
                    linear_gradient(
                        180.,
                        linear_color_stop(rgb(fill.color_at(from)), 0.),
                        linear_color_stop(rgb(fill.color_at(to)), 1.),
                    )
                }
            };
            window.paint_path(path, fill);
        },
    );
    div()
        .id(("bubble-tail", row))
        .test_support()
        .absolute()
        .bottom_0()
        .w(width)
        .h(height)
        .child(drawn.size_full())
        .when(right, |tail| tail.right(-width))
        .when(!right, |tail| tail.left(-width))
}

#[cfg(test)]
mod tests {
    use super::{OutgoingFill, area_for, slice_of, tail_reach};
    use gpui_kit::{Bounds, WindowId, point, px, size};
    use quill::telegram::envelope::{BackgroundFill, ThemeSettings};

    fn settings(fill: Option<BackgroundFill>, accent: Option<u32>) -> ThemeSettings {
        ThemeSettings {
            accent_color: 0x112233,
            background: None,
            outgoing_fill: fill,
            outgoing_accent_color: accent,
        }
    }

    #[test]
    fn a_tail_reaches_from_the_bubble_to_its_tip() {
        assert!(tail_reach(0.).abs() < 1e-5);
        assert!((tail_reach(1.) - 1.).abs() < 1e-5);
        // A point of the curve: half way along it.
        assert!((tail_reach(0.625) - 0.325).abs() < 1e-5);
    }

    #[test]
    fn theme_fills_keep_every_color_in_order() {
        let fill = OutgoingFill::from_theme(
            &settings(
                Some(BackgroundFill::Freeform(vec![
                    0x000000, 0x0000ff, 0x00ff00, 0xff0000,
                ])),
                None,
            ),
            false,
        );
        assert_eq!(fill.colors(), &[0x000000, 0x0000ff, 0x00ff00, 0xff0000]);
        assert!(fill.is_gradient());
        assert_eq!(fill.color_at(0.0), 0x000000);
        assert_eq!(fill.color_at(1.0), 0xff0000);
        let one =
            OutgoingFill::from_theme(&settings(Some(BackgroundFill::Solid(0xabcdef)), None), true);
        assert!(!one.is_gradient());
        assert_eq!(one.solid(), 0xabcdef);
        assert_eq!(one.text_rgb(), 0xffffff, "night: white");
        assert_eq!(
            one.with_text_rgb(Some(0xc2c2cf)).text_rgb(),
            0xc2c2cf,
            "app theme foreground override"
        );
        assert_eq!(fill.text_rgb(), 0x000000, "day: black");
    }

    #[test]
    fn without_a_fill_the_outgoing_accent_then_the_accent_colors_bubbles() {
        assert_eq!(
            OutgoingFill::from_theme(&settings(None, Some(0x445566)), false).solid(),
            0x445566
        );
        assert_eq!(
            OutgoingFill::from_theme(&settings(None, None), false).solid(),
            0x112233
        );
    }

    #[test]
    fn a_bubble_ignores_the_area_another_window_reported() {
        let area = Bounds::new(point(px(0.), px(100.)), size(px(300.), px(400.)));
        let main = WindowId::from(1_u64);
        let chat = WindowId::from(2_u64);
        assert_eq!(area_for(Some((main, area)), main), Some(area));
        assert_eq!(area_for(Some((main, area)), chat), None);
        assert_eq!(area_for(None, main), None);
    }

    #[test]
    fn bubbles_take_the_slice_of_the_area_they_cover() {
        let area = Bounds::new(point(px(0.), px(100.)), size(px(300.), px(400.)));
        assert_eq!(slice_of(area, px(100.), px(300.)), (0.0, 0.5));
        assert_eq!(slice_of(area, px(50.), px(600.)), (0.0, 1.0), "clamped");
        let empty = Bounds::new(point(px(0.), px(0.)), size(px(10.), px(0.)));
        assert_eq!(slice_of(empty, px(0.), px(5.)), (0.0, 1.0));
    }
}
