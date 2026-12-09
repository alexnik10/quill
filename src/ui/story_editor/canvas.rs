//! The canvas element: the 9:16 story fitted in its area, painted from a
//! `Frame` the editor prepares each render (the photo and every item as
//! ready screen images), with the selection, guides, caret and the live
//! stroke on top. The pointer goes back to the app in window pixels; the
//! fitted canvas is kept in `canvas_bounds` to map them.
#![deny(clippy::indexing_slicing)]

use super::paint::Brush;
use super::raster::pixmap_to_render;
use super::text_draw::caret_at;
use super::{Gesture, Mode, PaintTool, ShownKey, StoryEditor, TextEdit};
use crate::ui::app::QuillApp;
use crate::ui::owned_image::OwnedImage;
use gpui_kit::*;
use quill::story_scene::geometry::{Guide, Handle, corners, handle_center, to_canvas};
use quill::story_scene::{
    CANVAS_HEIGHT, CANVAS_WIDTH, EntryNumber, Item, ItemKind, Placement, Rect, ShapeItem,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// Entry numbers no scene entry takes, for the drawings that are not
/// items yet: the text being typed and the shape being drawn.
const TYPED_TEXT: EntryNumber = EntryNumber(u64::MAX);
const SHAPE_DRAFT: EntryNumber = EntryNumber(u64::MAX - 1);
const HANDLE_SIZE: f32 = 10.0;
const CORNER_RADIUS: f32 = 12.0;

/// The canvas on screen: where its top-left is and how many window pixels
/// one canvas pixel takes.
#[derive(Debug, Clone, Copy)]
pub(super) struct CanvasView {
    pub(super) bounds: Bounds<Pixels>,
}

impl CanvasView {
    /// The 9:16 canvas fitted and centred in `area`.
    pub(super) fn fit(area: Bounds<Pixels>) -> Self {
        let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
        let zoom = (aw / CANVAS_WIDTH as f32)
            .min(ah / CANVAS_HEIGHT as f32)
            .max(0.01);
        let (w, h) = (CANVAS_WIDTH as f32 * zoom, CANVAS_HEIGHT as f32 * zoom);
        let origin = point(
            area.origin.x + px((aw - w) / 2.0),
            area.origin.y + px((ah - h) / 2.0),
        );
        Self {
            bounds: Bounds {
                origin,
                size: size(px(w), px(h)),
            },
        }
    }

    /// Window pixels per canvas pixel.
    pub(super) fn zoom(&self) -> f64 {
        f64::from(f32::from(self.bounds.size.width)) / CANVAS_WIDTH
    }

    pub(super) fn to_canvas(self, at: Point<Pixels>) -> (f64, f64) {
        let zoom = self.zoom().max(f64::EPSILON);
        (
            f64::from(f32::from(at.x - self.bounds.origin.x)) / zoom,
            f64::from(f32::from(at.y - self.bounds.origin.y)) / zoom,
        )
    }

    pub(super) fn at(&self, (x, y): (f64, f64)) -> Point<Pixels> {
        let zoom = self.zoom() as f32;
        point(
            self.bounds.origin.x + px(x as f32 * zoom),
            self.bounds.origin.y + px(y as f32 * zoom),
        )
    }

    pub(super) fn rect(&self, rect: Rect) -> Bounds<Pixels> {
        Bounds::from_corners(
            self.at((rect.x, rect.y)),
            self.at((rect.x + rect.w, rect.y + rect.h)),
        )
    }
}

/// A selected item's outline and handles, in canvas pixels.
struct Outline {
    corners: [(f64, f64); 4],
    handles: Vec<(f64, f64)>,
}

impl Outline {
    fn of(placement: &Placement, handles: bool) -> Self {
        Self {
            corners: corners(placement),
            handles: if handles {
                [Handle::Left, Handle::Right]
                    .into_iter()
                    .map(|handle| handle_center(placement, handle))
                    .collect()
            } else {
                Vec::new()
            },
        }
    }
}

/// The live stroke as drawn while the pointer is down.
struct StrokeLook {
    points: Vec<(f64, f64)>,
    width: f64,
    color: Hsla,
}

/// The backdrop and the picture: under the video when there is one.
pub(super) struct Under {
    top: Hsla,
    bottom: Hsla,
    photo: Option<(Arc<RenderImage>, Rect)>,
}

/// Everything one paint of the canvas needs, ready.
pub(super) struct Frame {
    /// `None` once taken to be painted under a video.
    under: Option<Under>,
    items: Vec<(Arc<RenderImage>, Rect)>,
    stroke: Option<StrokeLook>,
    outlines: Vec<Outline>,
    guides: Vec<Guide>,
    caret: Option<((f64, f64), (f64, f64))>,
    cursor: CursorStyle,
}

fn hsla(color: quill::story_scene::Rgba) -> Hsla {
    gpui_kit::Rgba {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: f32::from(color.a) / 255.0,
    }
    .into()
}

impl StoryEditor {
    /// The photo's screen copy for the current edits, made again only when
    /// they changed.
    fn shown_photo(&mut self) -> Option<Arc<RenderImage>> {
        let key = ShownKey {
            angle: self.scene.edits.angle,
            flipped: self.scene.edits.flipped,
            enhance: self.scene.edits.enhance,
        };
        if let Some((shown, image)) = &self.photo.shown
            && *shown == key
        {
            return Some((**image).clone());
        }
        let edited = super::enhance::apply_edits(&self.photo.preview, &self.scene.edits);
        let pixmap = super::raster::rgba_to_pixmap(&edited)?;
        let image = pixmap_to_render(&pixmap)?;
        self.photo.shown = Some((key, OwnedImage::new(image.clone())));
        Some(image)
    }

    /// The frame to paint, with item images drawn at `scale` window device
    /// pixels per canvas pixel.
    pub(super) fn prepare_frame(&mut self, scale: f32) -> Frame {
        let photo = self.shown_photo().map(|image| (image, self.media_rect()));
        let hidden = match &self.text {
            TextEdit::Typing {
                target: Some(number),
                ..
            } => Some(*number),
            _ => None,
        };
        let mut drawn: Vec<(EntryNumber, Item)> = self
            .scene
            .items()
            .into_iter()
            .filter(|(number, _)| Some(*number) != hidden)
            .map(|(number, item)| (number, item.clone()))
            .collect();
        let mut outlines = Vec::new();
        let mut caret = None;
        if let TextEdit::Typing {
            item, placement, ..
        } = &self.text
        {
            let typed = Item {
                placement: *placement,
                kind: ItemKind::Text(item.clone()),
            };
            outlines.push(Outline::of(placement, false));
            caret = Some(self.caret_line(item, placement));
            drawn.push((TYPED_TEXT, typed));
        }
        if let Gesture::Shape {
            kind,
            fill,
            from,
            to,
        } = &self.gesture
        {
            let (w, h) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
            if w > 1.0 && h > 1.0 {
                drawn.push((
                    SHAPE_DRAFT,
                    Item {
                        placement: Placement::centered(
                            (from.0 + to.0) / 2.0,
                            (from.1 + to.1) / 2.0,
                            w,
                            h / w,
                            f64::MAX,
                        ),
                        kind: ItemKind::Shape(ShapeItem {
                            shape: *kind,
                            color: self.brushes.color(),
                            stroke: f64::from(self.brushes.base_width()),
                            fill: *fill,
                            bend: 0.0,
                        }),
                    },
                ));
            }
        }
        if self.video_unlocked() {
            let rect = self.media_rect();
            outlines.push(Outline {
                corners: [
                    (rect.x, rect.y),
                    (rect.x + rect.w, rect.y),
                    (rect.x + rect.w, rect.y + rect.h),
                    (rect.x, rect.y + rect.h),
                ],
                handles: Vec::new(),
            });
        }
        let selected = self.selected();
        let single = selected.len() == 1;
        for number in &selected {
            if let Some(item) = self.scene.item(*number) {
                outlines.push(Outline::of(&item.placement, single));
            }
        }
        let items = drawn
            .iter()
            .filter_map(|(number, item)| {
                let display = self.cache.get(*number, item, &self.assets, scale)?;
                Some((display.image, display.bounds))
            })
            .collect();
        let stroke = match &self.gesture {
            Gesture::Stroke(stroke) => {
                let color = match stroke.tool {
                    Brush::Blur | Brush::Eraser => gpui_kit::black().opacity(0.25),
                    _ => hsla(stroke.preview_color()),
                };
                Some(StrokeLook {
                    points: stroke
                        .smoothed()
                        .into_iter()
                        .map(|(x, y)| (f64::from(x), f64::from(y)))
                        .collect(),
                    width: f64::from(stroke.width),
                    color,
                })
            }
            _ => None,
        };
        let cursor = match &self.mode {
            Mode::Transform => CursorStyle::OpenHand,
            Mode::Paint {
                tool: PaintTool::Shape { .. },
                ..
            } => CursorStyle::Crosshair,
            Mode::Paint { .. } => match self.gesture {
                Gesture::Move { .. } | Gesture::Handle { .. } => CursorStyle::ClosedHand,
                _ => CursorStyle::Crosshair,
            },
        };
        Frame {
            under: Some(Under {
                top: hsla(self.scene.background.top),
                bottom: hsla(self.scene.background.bottom),
                photo,
            }),
            items,
            stroke,
            outlines,
            guides: self.guides.clone(),
            caret,
            cursor,
        }
    }

    /// The caret's line in canvas pixels, from the text field's cursor
    /// (`text_cursor`, in characters).
    fn caret_line(
        &self,
        item: &quill::story_scene::TextItem,
        placement: &Placement,
    ) -> ((f64, f64), (f64, f64)) {
        let (w, h) = placement.size();
        let (x, top, height) = caret_at(item, self.text_cursor);
        let local = |y: f64| (x - w / 2.0, y - h / 2.0);
        let (ax, ay) = local(top);
        let (bx, by) = local(top + height);
        (to_canvas(placement, ax, ay), to_canvas(placement, bx, by))
    }
}

/// A polyline through `points`, stroked `width` wide.
fn polyline(
    view: &CanvasView,
    points: &[(f64, f64)],
    width: Pixels,
    closed: bool,
) -> Option<gpui_kit::gpui::Path> {
    let mut builder = PathBuilder::stroke(width);
    let mut iter = points.iter().map(|p| view.at(*p));
    let first = iter.next()?;
    builder.move_to(first);
    let mut any = false;
    for next in iter {
        builder.line_to(next);
        any = true;
    }
    if !any {
        builder.line_to(point(first.x + px(0.1), first.y));
    }
    if closed {
        builder.close();
    }
    builder.build().ok()
}

impl Frame {
    /// Take the backdrop and picture out, to paint them under a video.
    pub(super) fn take_under(&mut self) -> Option<Under> {
        self.under.take()
    }
}

fn paint_under(under: &Under, view: CanvasView, window: &mut Window) {
    window.paint_quad(PaintQuad {
        corner_radii: Corners::all(px(CORNER_RADIUS)),
        ..fill(
            view.bounds,
            linear_gradient(
                180.0,
                linear_color_stop(under.top, 0.0),
                linear_color_stop(under.bottom, 1.0),
            ),
        )
    });
    if let Some((image, rect)) = &under.photo {
        window.with_content_mask(Some(ContentMask::rect(view.bounds)), |window| {
            let at = view.rect(*rect);
            let _ = window.paint_image(at, at, Corners::default(), image.clone(), 0, false);
        });
    }
}

/// The backdrop and picture alone, fitted like the canvas.
pub(super) fn under_element(under: Under) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| paint_under(&under, CanvasView::fit(area), window),
    )
    .size_full()
}

/// The canvas element. `on_pointer` receives window positions.
pub(super) fn canvas_element(
    frame: Frame,
    bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>>,
    app: WeakEntity<QuillApp>,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |area, hitbox, window, _| {
            let view = CanvasView::fit(area);
            bounds_cell.set(Some(view.bounds));
            if let Some(under) = &frame.under {
                paint_under(under, view, window);
            }
            window.with_content_mask(Some(ContentMask::rect(view.bounds)), |window| {
                for (image, rect) in &frame.items {
                    let at = view.rect(*rect);
                    let _ = window.paint_image(at, at, Corners::default(), image.clone(), 0, false);
                }
                if let Some(stroke) = &frame.stroke {
                    let width = px((stroke.width * view.zoom()) as f32).max(px(1.0));
                    if let Some(path) = polyline(&view, &stroke.points, width, false) {
                        window.paint_path(path, stroke.color);
                    }
                }
                for guide in &frame.guides {
                    let (from, to) = match guide {
                        Guide::Vertical(x) => ((*x, 0.0), (*x, CANVAS_HEIGHT)),
                        Guide::Horizontal(y) => ((0.0, *y), (CANVAS_WIDTH, *y)),
                    };
                    if let Some(path) = polyline(&view, &[from, to], px(2.0), false) {
                        window.paint_path(path, gpui_kit::white().opacity(0.6));
                    }
                }
                for outline in &frame.outlines {
                    let mut ring = outline.corners.to_vec();
                    if let Some(first) = ring.first().copied() {
                        ring.push(first);
                    }
                    if let Some(path) = polyline(&view, &ring, px(1.0), false) {
                        window.paint_path(path, gpui_kit::white().opacity(0.9));
                    }
                    for handle in &outline.handles {
                        let at = view.at(*handle);
                        window.paint_quad(quad(
                            Bounds::centered_at(at, size(px(HANDLE_SIZE), px(HANDLE_SIZE))),
                            Corners::all(px(HANDLE_SIZE / 2.0)),
                            gpui_kit::white(),
                            px(1.0),
                            gpui_kit::black().opacity(0.3),
                            BorderStyle::Solid,
                        ));
                    }
                }
                if let Some((top, bottom)) = frame.caret
                    && let Some(path) = polyline(&view, &[top, bottom], px(2.0), false)
                {
                    window.paint_path(path, gpui_kit::white());
                }
            });
            window.set_cursor_style(frame.cursor, &hitbox);
            let down_app = app.clone();
            let down_hitbox = hitbox.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && down_hitbox.is_hovered(window)
                {
                    let (position, shift) = (event.position, event.modifiers.shift);
                    let _ = down_app.update(cx, |this, cx| {
                        this.story_editor_press(position, shift, window, cx);
                    });
                }
            });
            let move_app = app.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left)
                {
                    let (position, shift) = (event.position, event.modifiers.shift);
                    let _ = move_app.update(cx, |this, cx| {
                        this.story_editor_drag(position, shift, cx);
                    });
                }
            });
            let up_app = app.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    let (position, shift) = (event.position, event.modifiers.shift);
                    let _ = up_app.update(cx, |this, cx| {
                        this.story_editor_release(position, shift, cx);
                    });
                }
            });
            let wheel_hitbox = hitbox.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && wheel_hitbox.is_hovered(window) {
                    let delta = f64::from(f32::from(event.delta.pixel_delta(px(40.0)).y));
                    let zoom_key = event.modifiers.secondary(cx);
                    let position = event.position;
                    let _ = app.update(cx, |this, cx| {
                        this.story_editor_wheel(position, delta, zoom_key, cx);
                    });
                }
            });
        },
    )
    .size_full()
}
