//! Pointer and keys on the story editor, in canvas pixels. Each press
//! starts one `Gesture`; the release ends it and writes the log entry it
//! makes (a stroke, a move, a resize, a shape).
#![deny(clippy::indexing_slicing)]

use super::paint::{Brush, LiveStroke, new_scene_file};
use super::{EnhanceLabel, Gesture, Mode, PaintTool, Panel, StoryEditor, TextEdit};
use quill::clock::Instant;
use quill::story_scene::geometry::{
    HandleDrag, MAX_IMAGE_SIZE_RATIO, MAX_SIZE_RATIO, clamp_center, contains, default_item_width,
    drag_handle, handle_at, pan_media, snap, zoom_media,
};
use quill::story_scene::{
    EntryNumber, EraseChange, Item, ItemKind, LineItem, Placement, ShapeItem, ShapeKind,
};
use std::time::Duration;

/// Screen pixels, turned into canvas pixels by `zoom`.
const HANDLE_RADIUS: f64 = 10.0;
const SNAP_TRIGGER: f64 = 12.0;
const SHAPE_DRAG_THRESHOLD: f64 = 4.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// The wheel's enhance step per notch (tdesktop: 5 per 120 units).
const ENHANCE_STEP: f64 = 5.0;
/// Ctrl+wheel zoom per pixel of scroll (tdesktop `1.0015 ^ delta`).
const ZOOM_BASE: f64 = 1.0015;

/// A pointer event on the canvas.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pointer {
    pub(super) at: (f64, f64),
    /// Screen pixels per canvas pixel.
    pub(super) zoom: f64,
    pub(super) shift: bool,
    pub(super) now: Instant,
}

impl Pointer {
    fn canvas(&self, screen: f64) -> f64 {
        screen / self.zoom.max(f64::EPSILON)
    }
}

/// What a press asks of the app around the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PressOutcome {
    Nothing,
    /// A double click opened a text for typing: the text field takes focus.
    EditText,
    /// A double click on an area item: its box or picker opens.
    EditArea(EntryNumber),
}

/// A key the editor hands back to the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyOutcome {
    /// Not the editor's key.
    Ignored,
    Handled,
    /// Enter in Transform: go to the send box.
    Next,
    /// Esc with nothing left to back out of: cancel the editor.
    Cancel,
    /// Ctrl+S: save the story to a file.
    Save,
    /// "A" / the text tool: the text field takes focus.
    StartText,
}

impl StoryEditor {
    /// The topmost selectable item under the point.
    fn item_at(&self, x: f64, y: f64, margin: f64) -> Option<EntryNumber> {
        self.scene
            .items()
            .into_iter()
            .rev()
            .find(|(_, item)| item.kind.selectable() && contains(&item.placement, x, y, margin))
            .map(|(number, _)| number)
    }

    pub(super) fn press(&mut self, pointer: Pointer) -> PressOutcome {
        let (x, y) = pointer.at;
        if self.panel != Panel::None && !self.panel.uses_media_panel() {
            self.panel = Panel::None;
        }
        let tool = match &self.mode {
            Mode::Transform => {
                self.gesture = Gesture::PanMedia {
                    from: pointer.at,
                    start: self.media_rect(),
                };
                return PressOutcome::Nothing;
            }
            Mode::Paint { tool, .. } => *tool,
        };
        if !matches!(self.text, TextEdit::None) {
            // A click outside the text keeps it (tdesktop `finishEditing`).
            self.finish_text(true);
            return PressOutcome::Nothing;
        }
        // The unlocked video: a press on it (and on no item) moves it; a
        // press anywhere else locks it again.
        if self.video_unlocked() {
            let on_item = self.item_at(x, y, pointer.canvas(HANDLE_RADIUS / 2.0));
            if on_item.is_none() && contains_rect(self.media_rect(), x, y) {
                self.gesture = Gesture::PanMedia {
                    from: pointer.at,
                    start: self.media_rect(),
                };
                return PressOutcome::Nothing;
            }
            self.lock_video();
        }
        if let PaintTool::Shape { kind, fill } = tool {
            self.selection.clear();
            self.gesture = Gesture::Shape {
                kind,
                fill,
                from: pointer.at,
                to: pointer.at,
            };
            return PressOutcome::Nothing;
        }
        // A handle of the one selected item.
        if let [only] = self.selected().as_slice()
            && let Some(item) = self.scene.item(*only)
            && let Some(handle) = handle_at(&item.placement, x, y, pointer.canvas(HANDLE_RADIUS))
        {
            self.gesture = Gesture::Handle {
                item: *only,
                handle,
                before: item.placement,
            };
            return PressOutcome::Nothing;
        }
        let Some(hit) = self.item_at(x, y, pointer.canvas(HANDLE_RADIUS / 2.0)) else {
            self.selection.clear();
            self.gesture = Gesture::Stroke(LiveStroke::start(&self.brushes, (x as f32, y as f32)));
            return PressOutcome::Nothing;
        };
        let double = self.last_press.is_some_and(|(at, number)| {
            number == hit && pointer.now.saturating_duration_since(at) <= DOUBLE_CLICK
        });
        self.last_press = Some((pointer.now, hit));
        if !double {
            // Only the first click of this double click may be undone.
            self.last_cycle = None;
        }
        if double && self.start_editing(hit) {
            self.last_press = None;
            return PressOutcome::EditText;
        }
        if double && self.is_area(hit) {
            // The first click of the two may have turned its style; the
            // double click means "edit" instead (tdesktop
            // `mouseDoubleClickEvent` undoes the cycle).
            self.undo_area_cycle(hit);
            self.last_press = None;
            self.gesture = Gesture::Idle;
            return PressOutcome::EditArea(hit);
        }
        let tapped_selected = !pointer.shift && self.selection.as_slice() == [hit];
        if pointer.shift && self.selection.contains(&hit) {
            self.selection.retain(|number| *number != hit);
        } else if pointer.shift {
            self.selection.push(hit);
            self.lock_video();
        } else if !self.selection.contains(&hit) {
            self.select(hit);
        }
        // Every press brings the item to the front (tdesktop `raiseToTop`).
        self.scene.raise_to_top(hit);
        let before = self
            .selected()
            .into_iter()
            .filter_map(|number| Some((number, self.scene.item(number)?.placement)))
            .collect();
        self.gesture = Gesture::Move {
            from: pointer.at,
            before,
            moved: false,
            tapped_selected: tapped_selected.then_some(hit),
        };
        PressOutcome::Nothing
    }

    pub(super) fn drag(&mut self, pointer: Pointer) {
        let (x, y) = pointer.at;
        match &mut self.gesture {
            Gesture::Idle => {}
            Gesture::PanMedia { from, start } => {
                let rect = pan_media(*start, x - from.0, y - from.1);
                self.scene.edits.canvas_rect = Some(rect);
            }
            Gesture::Stroke(stroke) => stroke.push((x as f32, y as f32)),
            Gesture::Shape { to, .. } => *to = pointer.at,
            Gesture::Move {
                from,
                before,
                moved,
                ..
            } => {
                let (dx, dy) = (x - from.0, y - from.1);
                *moved = *moved || dx.abs() > f64::EPSILON || dy.abs() > f64::EPSILON;
                let single = before.len() == 1;
                let mut guides = Vec::new();
                let moves: Vec<(EntryNumber, Placement)> = before
                    .iter()
                    .map(|(number, start)| {
                        let mut next = Placement {
                            x: start.x + dx,
                            y: start.y + dy,
                            ..*start
                        };
                        if single && pointer.shift {
                            let (snapped, found) = snap(&next, pointer.canvas(SNAP_TRIGGER));
                            next = snapped;
                            guides = found;
                        }
                        clamp_center(&mut next);
                        (*number, next)
                    })
                    .collect();
                for (number, placement) in moves {
                    let z = self
                        .scene
                        .item(number)
                        .map_or(placement.z, |item| item.placement.z);
                    self.scene
                        .set_placement(number, Placement { z, ..placement });
                }
                self.guides = guides;
            }
            Gesture::Handle {
                item,
                handle,
                before,
            } => {
                let max_ratio = match self.scene.item(*item).map(|item| &item.kind) {
                    Some(ItemKind::Image(_) | ItemKind::Sticker(_) | ItemKind::Video(_)) => {
                        MAX_IMAGE_SIZE_RATIO
                    }
                    _ => MAX_SIZE_RATIO,
                };
                let drag = if pointer.shift {
                    HandleDrag::RotateSnapped
                } else {
                    HandleDrag::ResizeRotate
                };
                let next = drag_handle(before, *handle, x, y, drag, max_ratio);
                let item = *item;
                self.scene.set_placement(item, next);
            }
        }
    }

    pub(super) fn release(&mut self, pointer: Pointer) {
        match std::mem::replace(&mut self.gesture, Gesture::Idle) {
            Gesture::Idle | Gesture::PanMedia { .. } => {}
            Gesture::Stroke(stroke) => self.finish_stroke(&stroke),
            Gesture::Move {
                before,
                moved,
                tapped_selected,
                ..
            } => {
                if moved {
                    self.scene.commit_placements(&before);
                } else if let Some(number) = tapped_selected {
                    // A click on the one selected pill turns its style.
                    self.cycle_area_style(number);
                }
            }
            Gesture::Handle { item, before, .. } => {
                self.bake_text_scale(item, &before);
                self.scene.commit_placements(&[(item, before)]);
            }
            Gesture::Shape {
                kind,
                fill,
                from,
                to,
            } => self.finish_shape(kind, fill, from, to, &pointer),
        }
        self.guides.clear();
    }

    /// The stroke becomes a stroke item, a blur item, or cuts the strokes
    /// under it.
    fn finish_stroke(&mut self, stroke: &LiveStroke) {
        if stroke.points.len() < 2 {
            return;
        }
        let made = match stroke.tool {
            Brush::Pen | Brush::Arrow | Brush::Marker => stroke.paint_raster(),
            Brush::Blur => self
                .render_canvas(1.0)
                .and_then(|under| stroke.blur_raster(&under)),
            Brush::Eraser => {
                self.erase_with(stroke);
                return;
            }
        };
        let Some((rect, pixels)) = made else {
            return;
        };
        let (width, height) = pixels.dimensions();
        let file = new_scene_file(&self.work_dir, "stroke");
        self.keep_file(file.clone(), pixels);
        let placement = Placement::centered(
            rect.x + f64::from(width) / 2.0,
            rect.y + f64::from(height) / 2.0,
            f64::from(width.max(1)),
            f64::from(height.max(1)) / f64::from(width.max(1)),
            0.0,
        );
        self.scene.add(Item {
            placement,
            kind: ItemKind::Line(LineItem {
                file,
                left: rect.x,
                top: rect.y,
                width,
                height,
            }),
        });
    }

    /// The eraser: every stroke it crosses loses those pixels, as one log
    /// entry.
    fn erase_with(&mut self, stroke: &LiveStroke) {
        let lines: Vec<(EntryNumber, LineItem)> = self
            .scene
            .items()
            .into_iter()
            .filter_map(|(number, item)| match &item.kind {
                ItemKind::Line(line) => Some((number, line.clone())),
                _ => None,
            })
            .collect();
        let mut changes = Vec::new();
        for (number, line) in lines {
            let Some(pixels) = self.assets.files.get(&line.file).cloned() else {
                continue;
            };
            let Some(cut) = stroke.erase(&line, &pixels) else {
                continue;
            };
            let file = new_scene_file(&self.work_dir, "stroke");
            self.keep_file(file.clone(), cut);
            changes.push(EraseChange {
                item: number,
                after: LineItem {
                    file,
                    ..line.clone()
                },
                before: line,
            });
        }
        self.scene.erase(changes);
    }

    /// An armed shape drawn from `from` to `to`; a plain click places it
    /// at its default size there.
    fn finish_shape(
        &mut self,
        kind: ShapeKind,
        fill: bool,
        from: (f64, f64),
        to: (f64, f64),
        pointer: &Pointer,
    ) {
        if let Mode::Paint { tool, .. } = &mut self.mode {
            *tool = PaintTool::Draw;
        }
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let dragged = dx.hypot(dy) >= pointer.canvas(SHAPE_DRAG_THRESHOLD);
        let placement = if !dragged {
            Placement::centered(from.0, from.1, default_item_width(), kind.aspect(), 0.0)
        } else if kind == ShapeKind::Arrow {
            let mut angle = dy.atan2(dx).to_degrees();
            if pointer.shift {
                angle = (angle / 45.0).round() * 45.0;
            }
            Placement {
                rotation: angle,
                ..Placement::centered(
                    (from.0 + to.0) / 2.0,
                    (from.1 + to.1) / 2.0,
                    dx.hypot(dy),
                    kind.aspect(),
                    0.0,
                )
            }
        } else {
            let width = dx.abs().max(1.0);
            let aspect = if pointer.shift {
                kind.aspect()
            } else {
                dy.abs().max(1.0) / width
            };
            let height = width * aspect;
            Placement::centered(
                from.0 + dx.signum() * width / 2.0,
                from.1 + dy.signum() * height / 2.0,
                width,
                aspect,
                0.0,
            )
        };
        let number = self.scene.add(Item {
            placement,
            kind: ItemKind::Shape(ShapeItem {
                shape: kind,
                color: self.brushes.color(),
                stroke: f64::from(self.brushes.base_width()),
                fill: fill && kind != ShapeKind::Arrow,
                bend: 0.0,
            }),
        });
        self.select(number);
    }

    /// The wheel over the canvas in Transform: Ctrl (Cmd) zooms the photo
    /// around the pointer, a plain wheel changes Enhance.
    pub(super) fn wheel(&mut self, at: (f64, f64), delta: f64, zoom_key: bool, now: Instant) {
        if self.mode.is_paint() && !self.video_unlocked() {
            return;
        }
        if zoom_key {
            let rect = zoom_media(
                self.media_rect(),
                self.fitted_rect(),
                ZOOM_BASE.powf(delta),
                at.0,
                at.1,
            );
            self.scene.edits.canvas_rect = Some(rect);
            return;
        }
        // Enhance is for photos (tdesktop `EditorData.story` with a photo).
        if self.video.is_some() || self.mode.is_paint() {
            return;
        }
        let step = (delta / 120.0 * ENHANCE_STEP).round();
        let next = (f64::from(self.scene.edits.enhance) + step).clamp(0.0, 100.0) as u8;
        if next != self.scene.edits.enhance {
            self.scene.edits.enhance = next;
            self.photo.shown = None;
        }
        self.enhance_label = EnhanceLabel::Shown { since: now };
    }

    /// A key while the canvas has focus. `command` is Ctrl, or Cmd on
    /// macOS.
    pub(super) fn key(&mut self, key: &str, command: bool, shift: bool) -> KeyOutcome {
        let paint = self.mode.is_paint();
        match (key, command, shift) {
            ("escape", _, _) => {
                if self.escape() {
                    KeyOutcome::Handled
                } else {
                    KeyOutcome::Cancel
                }
            }
            ("enter", false, _) => {
                if paint {
                    self.keep_paint();
                    KeyOutcome::Handled
                } else {
                    KeyOutcome::Next
                }
            }
            ("s", true, false) if !self.selected().is_empty() => {
                self.flip_selected();
                KeyOutcome::Handled
            }
            ("s", true, _) => KeyOutcome::Save,
            ("z", true, false) if paint => {
                self.undo();
                KeyOutcome::Handled
            }
            ("z", true, true) if paint => {
                self.redo();
                KeyOutcome::Handled
            }
            ("d", true, _) if paint => {
                self.duplicate_selected();
                KeyOutcome::Handled
            }
            ("]", true, _) if paint => {
                self.step_z(true);
                KeyOutcome::Handled
            }
            ("[", true, _) if paint => {
                self.step_z(false);
                KeyOutcome::Handled
            }
            ("delete" | "backspace", false, _) if paint && !self.selected().is_empty() => {
                self.delete_selected();
                KeyOutcome::Handled
            }
            ("/", false, true) | ("?", false, _) => {
                self.panel = if self.panel == Panel::Keys {
                    Panel::None
                } else {
                    Panel::Keys
                };
                KeyOutcome::Handled
            }
            ("a", false, false) if paint => {
                self.start_new_text();
                KeyOutcome::StartText
            }
            _ => KeyOutcome::Ignored,
        }
    }
}

/// Whether `(x, y)` is inside `rect`.
fn contains_rect(rect: quill::story_scene::Rect, x: f64, y: f64) -> bool {
    x >= rect.x && x <= rect.x + rect.w && y >= rect.y && y <= rect.y + rect.h
}
