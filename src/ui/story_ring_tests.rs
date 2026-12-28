use super::{CURVE, arc_fill, edge, ringed, unread_fill};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Context, Hsla, IntoElement, ParentElement, Pixels, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px, size, white,
};
use quill::story_ring::StoryRing;

/// On a solid row unread arcs take the row's text colour, and read ones
/// are still another colour.
#[test]
fn rings_on_a_solid_row_are_not_the_accent() {
    let text: Hsla = white();
    let muted = text.opacity(0.9);
    let unread = arc_fill(true, muted, Some(text));
    assert_eq!(unread.as_solid(), Some(text));
    let read = arc_fill(false, muted, Some(text));
    assert!(read.as_solid().is_some_and(|read| read.a < 0.6));
    assert_eq!(arc_fill(true, muted, None), unread_fill());
}

/// Every point of an arc is as far from the middle as every other: the ring
/// is as wide all the way round, where corners met it had nicks.
#[test]
fn an_arc_keeps_its_distance_from_the_middle() {
    let center = point(px(100.), px(80.));
    let radius = 27.;
    for (start, sweep) in [(90., 360.), (95., 110.), (205., -110.), (0., CURVE)] {
        let arc = edge(center, radius, start, sweep);
        let mut from = arc.start;
        for (to, control) in arc.curves {
            for step in 0..=8 {
                let t = step as f32 / 8.;
                let at = |a: Pixels, b: Pixels, c: Pixels| {
                    a * ((1. - t) * (1. - t)) + b * (2. * t * (1. - t)) + c * (t * t)
                };
                let x = f32::from(at(from.x, control.x, to.x) - center.x);
                let y = f32::from(at(from.y, control.y, to.y) - center.y);
                let off = (x * x + y * y).sqrt() - radius;
                assert!(off.abs() < 0.01, "{start} {sweep}: {off}");
            }
            from = to;
        }
    }
}

struct Ringed {
    size: f32,
    line: f32,
    at: f32,
}

impl Render for Ringed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let picture = StoryRing::avatar_size_with(self.size, self.line);
        div().pl(px(self.at)).pt(px(self.at)).child(ringed(
            div().size(px(picture)).into_any_element(),
            self.size,
            picture,
            None,
            |_, _| {},
        ))
    }
}

/// The ring stands evenly around its picture on every screen: at 125% it had
/// one device pixel of space on the left of a picture and three on the right.
#[gpui_kit::test]
fn the_ring_is_even_around_its_picture_at_every_scale(cx: &mut TestAppContext) {
    // The chat list's in each look, the stories over it, and the small ones.
    for (ring, line) in [(54., 2.), (46., 2.), (42., 2.), (32., 2.), (21., 1.5)] {
        for at in [10., 17.5, 22.3] {
            let window = cx.open_window(size(px(200.), px(200.)), move |_, _| Ringed {
                size: ring,
                line,
                at,
            });
            let mut vcx = VisualTestContext::from_window(window.into(), cx);
            for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 3.] {
                vcx.simulate_scale_factor_change(scale);
                vcx.run_until_parked();
                vcx.update(|window, cx| window.render_frame(cx));
                let part = |vcx: &mut VisualTestContext, name: &'static str| -> Bounds<Pixels> {
                    vcx.debug_bounds(name).expect(name)
                };
                let picture = part(&mut vcx, "ring-picture");
                let around = part(&mut vcx, "ring");
                let spaces = [
                    picture.left() - around.left(),
                    around.right() - picture.right(),
                    picture.top() - around.top(),
                    around.bottom() - picture.bottom(),
                ];
                for space in spaces {
                    let off = f32::from(space - spaces[0]).abs() * scale;
                    assert!(off < 0.01, "{ring} at {scale}: {spaces:?}");
                }
            }
        }
    }
}
