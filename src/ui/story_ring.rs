//! Story ring around a chat-list avatar (tdesktop
//! `Dialogs::Row::PaintCornerBadgeFrame`, `dialogs/dialogs_row.cpp:520-580`).
//! Geometry lives in `quill::story_ring`; this paints it.
#![deny(clippy::indexing_slicing)]

use super::chat_theme::accent_strong;
use gpui_kit::*;
use quill::story_ring::{READ_WIDTH, RingArc, StoryRing, UNREAD_WIDTH, arcs};
use quill::story_upload_ring::{RingFrame, RingInk};

/// Unread arcs: the accent, lighter towards the top right
/// (`Ui::UnreadStoryOutlineGradient` runs top-right to bottom-left).
fn unread_fill() -> Background {
    let base: Hsla = accent_strong().into();
    let light = hsla(
        (base.h + 0.07).fract(),
        base.s,
        (base.l + 0.14).min(0.85),
        base.a,
    );
    linear_gradient(
        225.,
        linear_color_stop(light, 0.),
        linear_color_stop(base, 1.),
    )
}

/// Read arcs: `dialogsUnreadBgMuted`, the muted grey of read badges.
fn read_fill(muted: Hsla) -> Background {
    muted.opacity(0.55).into()
}

/// The fill of a story's arc. `on_fill` is the one colour marks take on a
/// solid row, where the accent cannot be seen; read arcs stay fainter there
/// too, and thinner.
fn arc_fill(unread: bool, muted: Hsla, on_fill: Option<Hsla>) -> Background {
    match (unread, on_fill) {
        (true, Some(color)) => color.into(),
        (true, None) => unread_fill(),
        (false, _) => read_fill(muted),
    }
}

/// The widest piece of a circle drawn as one curve. Its middle is then less
/// than 0.01 off the circle for the largest ring.
const CURVE: f32 = 22.5;

/// One edge of an arc: where it starts, and its curves (end, control point).
struct Edge {
    start: Point<Pixels>,
    curves: Vec<(Point<Pixels>, Point<Pixels>)>,
}

fn on_circle(center: Point<Pixels>, radius: f32, degrees: f32) -> Point<Pixels> {
    // Counter-clockwise from 3 o'clock; screen y points down.
    let angle = degrees.to_radians();
    point(
        center.x + px(radius * angle.cos()),
        center.y - px(radius * angle.sin()),
    )
}

/// `sweep` degrees of a circle from `start`; a negative sweep goes back.
fn edge(center: Point<Pixels>, radius: f32, start: f32, sweep: f32) -> Edge {
    let steps = ((sweep.abs() / CURVE).ceil() as usize).max(1);
    let step = sweep / steps as f32;
    // The control point stands where the tangents of both ends meet.
    let control = radius / (step / 2.).to_radians().cos();
    Edge {
        start: on_circle(center, radius, start),
        curves: (0..steps)
            .map(|index| {
                let from = start + step * index as f32;
                (
                    on_circle(center, radius, from + step),
                    on_circle(center, control, from + step / 2.),
                )
            })
            .collect(),
    }
}

/// An arc as the filled shape between two circles, `width` apart. A stroke
/// along corners a few degrees apart showed nicks at some of them.
fn arc_path(center: Point<Pixels>, radius: f32, width: f32, arc: &RingArc) -> Option<Path> {
    let (outer, inner) = (radius + width / 2., (radius - width / 2.).max(0.));
    let there = edge(center, outer, arc.start, arc.sweep);
    let back = edge(center, inner, arc.start + arc.sweep, -arc.sweep);
    let mut path = PathBuilder::fill();
    path.move_to(there.start);
    for (to, control) in there.curves {
        path.curve_to(to, control);
    }
    if arc.sweep >= 360. {
        // Two whole circles; the space between them is what is filled.
        path.close();
        path.move_to(back.start);
    } else {
        path.line_to(back.start);
    }
    for (to, control) in back.curves {
        path.curve_to(to, control);
    }
    path.close();
    path.build().ok()
}

/// Between the ring and the end of the canvas it is painted on.
const ROOM: f32 = 2.;
const CUTOUT_PAD: f32 = 1.5;

/// `inner(size)` builds the avatar at the shrunken size; the ring is
/// painted over a `size` box so rows keep their layout. `muted` is the
/// read-arc colour (theme muted foreground); `on_fill` the colour of marks
/// on a solid row.
pub(super) fn with_story_ring(
    inner: impl FnOnce(f32) -> AnyElement,
    ring: StoryRing,
    size: f32,
    muted: Hsla,
    on_fill: Option<Hsla>,
) -> AnyElement {
    let (unread, read) = (UNREAD_WIDTH, READ_WIDTH);
    with_story_ring_sized(inner, ring, size, unread, read, None, muted, on_fill)
}

/// Like [`with_story_ring`], with explicit arc stroke widths and an optional
/// circular background cutout behind overlapping mini story thumbs.
#[allow(clippy::too_many_arguments)]
pub(super) fn with_story_ring_sized(
    inner: impl FnOnce(f32) -> AnyElement,
    ring: StoryRing,
    size: f32,
    unread_width: f32,
    read_width: f32,
    cutout_bg: Option<Hsla>,
    muted: Hsla,
    on_fill: Option<Hsla>,
) -> AnyElement {
    let avatar = StoryRing::avatar_size_with(size, unread_width);
    let segments = arcs(ring);
    let cutout = cutout_bg.map(|bg| {
        div()
            .absolute()
            .inset(px(-(size - avatar) / 2. - CUTOUT_PAD))
            .rounded_full()
            .bg(bg)
    });
    ringed(
        inner(avatar),
        size,
        avatar,
        cutout,
        move |center, window| {
            for arc in &segments {
                let width = if arc.unread { unread_width } else { read_width };
                if width <= 0. {
                    continue;
                }
                // The stroke is centred on the photo's edge, like
                // `outline = QRectF(0, 0, photoSize, photoSize)`.
                if let Some(path) = arc_path(center, size / 2., width, arc) {
                    window.paint_path(path, arc_fill(arc.unread, muted, on_fill));
                }
            }
        },
    )
}

/// `picture`, `avatar` wide, in the middle of a `size` box, and `paint`
/// around the picture's own centre. The picture stands on whole device
/// pixels, so where the space around it is an odd number of them it is half
/// a pixel off the box's centre: a ring around the box's centre had one
/// device pixel more on one side.
fn ringed(
    picture: AnyElement,
    size: f32,
    avatar: f32,
    behind: Option<Div>,
    paint: impl FnOnce(Point<Pixels>, &mut Window) + 'static,
) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .debug_selector(|| "ring-picture".into())
                .relative()
                .flex_none()
                .children(behind)
                .child(picture)
                .child(
                    div()
                        .debug_selector(|| "ring".into())
                        .absolute()
                        .inset(px(-(size - avatar) / 2. - ROOM))
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| paint(bounds.center(), window),
                            )
                            .size_full(),
                        ),
                ),
        )
        .into_any_element()
}

/// [`with_story_ring`] for a post on its way: the upload arc (or the red
/// ring of a failed post, in `attention`) instead of the story segments.
pub(super) fn with_upload_ring(
    inner: impl FnOnce(f32) -> AnyElement,
    frame: RingFrame,
    size: f32,
    attention: Hsla,
) -> AnyElement {
    let avatar = StoryRing::avatar_size(size);
    let arc = RingArc {
        start: frame.start,
        sweep: frame.sweep.clamp(0., 360.),
        unread: true,
    };
    ringed(inner(avatar), size, avatar, None, move |center, window| {
        let Some(path) = arc_path(center, size / 2., UNREAD_WIDTH, &arc) else {
            return;
        };
        let fill = if frame.ink == RingInk::Attention {
            attention.opacity(frame.opacity).into()
        } else {
            unread_fill().opacity(frame.opacity)
        };
        window.paint_path(path, fill);
    })
}

#[cfg(test)]
#[path = "story_ring_tests.rs"]
mod tests;
