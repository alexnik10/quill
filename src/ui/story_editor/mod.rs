//! The story editor (Telegram Desktop 7.4.5 to 7.4.7, `editor/photo_editor.cpp`
//! with `EditorData.story`): a 9:16 canvas over the app with the picked
//! photo on it. Transform mode pans, zooms, turns, flips and enhances the
//! photo and holds the caption bar; Paint mode draws, writes, places
//! stickers, emoji and shapes, all as items of one scene
//! (`quill::story_scene`). "Next" renders the story and hands it to the
//! send box (`ui/story_composer.rs`).
//!
//! What the person is doing is one value each: the mode (`Mode`), the
//! pointer gesture (`Gesture`), the text being typed (`TextEdit`) and the
//! render on its way (`Stage`). Leaving a value drops what it held.
#![deny(clippy::indexing_slicing)]

mod areas_draw;
mod areas_edit;
mod areas_geo;
mod areas_ui;
mod bars;
mod canvas;
mod clips;
mod compose;
mod compose_video;
#[cfg(feature = "demo-capture")]
mod demo;
pub(super) mod enhance;
mod flow;
mod input;
mod music;
mod paint;
mod picks;
mod post_card;
mod raster;
mod repost;
mod round;
mod text_draw;
mod text_edit;
mod video;
mod video_strip;
mod view;

#[cfg(test)]
mod tests;

use self::paint::{Brushes, LiveStroke};
use self::raster::{Assets, DisplayCache};
use gpui_kit::Task;
use image::RgbaImage;
use quill::story_scene::geometry::{Guide, Handle};
use quill::story_scene::{
    EntryNumber, Item, ItemKind, Placement, Rect, ShapeKind, StoryScene, TextItem,
};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) use self::text_edit::TextPrefs;

/// The photo the story is made from, and its screen copy with the
/// Transform edits applied.
pub(super) struct Photo {
    /// Full size, as decoded.
    pub(super) pixels: Arc<RgbaImage>,
    /// At most 1600 px, for the screen and for Enhance's look-up table.
    pub(super) preview: Arc<RgbaImage>,
    /// `preview` turned, flipped and enhanced as the edits say, and the
    /// edits it was made for.
    pub(super) shown: Option<(ShownKey, crate::ui::owned_image::OwnedImage)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShownKey {
    pub(super) angle: u16,
    pub(super) flipped: bool,
    pub(super) enhance: u8,
}

/// What Paint mode is doing besides drawing: nothing, or a shape armed by
/// the Shapes menu that the next drag on the canvas draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaintTool {
    Draw,
    Shape { kind: ShapeKind, fill: bool },
}

/// The editor's two modes. Paint keeps the scene as it was when Paint
/// opened, so Cancel can put it back (tdesktop `Scene::save` / `restore`).
pub(super) enum Mode {
    Transform,
    Paint {
        saved: Box<StoryScene>,
        tool: PaintTool,
    },
}

impl Mode {
    pub(super) fn is_paint(&self) -> bool {
        matches!(self, Mode::Paint { .. })
    }
}

/// The pointer gesture in progress. Each holds what it started from, so
/// the release knows what changed.
enum Gesture {
    Idle,
    /// Transform: dragging the photo.
    PanMedia {
        from: (f64, f64),
        start: Rect,
    },
    /// Paint: a brush stroke.
    Stroke(LiveStroke),
    /// Paint: dragging the selected items; `before` is their placement at
    /// the press, for the log.
    Move {
        from: (f64, f64),
        before: Vec<(EntryNumber, Placement)>,
        moved: bool,
        /// The press was on the item that was already the only selection:
        /// a click without a move turns a pill's style.
        tapped_selected: Option<EntryNumber>,
    },
    /// Paint: a handle of `item`.
    Handle {
        item: EntryNumber,
        handle: Handle,
        before: Placement,
    },
    /// Paint: drawing an armed shape from `from` to `to`.
    Shape {
        kind: ShapeKind,
        fill: bool,
        from: (f64, f64),
        to: (f64, f64),
    },
}

/// The text tool. Typing goes to a hidden text field (so input methods,
/// paste and the field's own undo work); the canvas draws the text live
/// from it.
pub(super) enum TextEdit {
    None,
    Typing {
        /// `None` for a new text; an existing one is hidden while typed.
        target: Option<EntryNumber>,
        item: TextItem,
        placement: Placement,
    },
}

/// What the editor is waiting on.
pub(super) enum Stage {
    Editing,
    /// "Next": the story renders off the UI thread; dropping the task
    /// drops the render.
    Composing {
        #[allow(dead_code)]
        task: Task<()>,
    },
    /// The send box is up with the rendered story; the editor stays behind
    /// it so Back returns to the same edit.
    Sending,
    /// Save to File: a path is being asked for and the file written.
    Saving {
        task: Task<()>,
    },
}

/// A panel over the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    None,
    /// The shared emoji / sticker / GIF panel, its picks landing here.
    Media,
    /// The Shapes menu.
    Shapes,
    /// The keyboard shortcuts legend.
    Keys,
    /// The caption's period menu.
    Period,
    /// "Discard changes?" on Cancel.
    Discard,
    /// The emoji panel choosing the reaction a reaction item suggests.
    Reaction(EntryNumber),
    /// The link box: a new link pill, or the one it edits.
    Link(Option<EntryNumber>),
}

impl Panel {
    /// The shared emoji / sticker panel is open for the editor.
    pub(super) fn uses_media_panel(self) -> bool {
        matches!(self, Panel::Media | Panel::Reaction(_))
    }
}

/// When Enhance last changed, for its label's fade (600 ms shown, 350 ms
/// fade), on the frame clock.
pub(super) enum EnhanceLabel {
    Hidden,
    Shown { since: quill::clock::Instant },
}

pub(super) struct StoryEditor {
    /// The composer opening this editor belongs to: a render that lands
    /// after another composer opened is dropped.
    pub(super) composer_id: u64,
    /// The picture under everything: the photo, or a video's still frame.
    pub(super) photo: Photo,
    /// A video story: the clip, its loop and its trim strip.
    video: Option<video::StoryVideo>,
    pub(super) scene: StoryScene,
    /// The scene's draft blob when the editor opened: "changed" compares
    /// against it.
    pub(super) opened_as: serde_json::Value,
    assets: Assets,
    cache: DisplayCache,
    pub(super) mode: Mode,
    gesture: Gesture,
    pub(super) selection: Vec<EntryNumber>,
    pub(super) text: TextEdit,
    /// The text field's cursor, in characters, for the caret.
    pub(super) text_cursor: usize,
    pub(super) text_prefs: TextPrefs,
    brushes: Brushes,
    pub(super) guides: Vec<Guide>,
    pub(super) panel: Panel,
    pub(super) stage: Stage,
    pub(super) enhance_label: EnhanceLabel,
    /// Strokes and emoji pictures made here are written under it.
    pub(super) work_dir: PathBuf,
    /// Where the canvas was drawn last frame, for the pointer.
    pub(super) canvas_bounds:
        std::rc::Rc<std::cell::Cell<Option<gpui_kit::Bounds<gpui_kit::Pixels>>>>,
    /// The last press, for double-click.
    pub(super) last_press: Option<(quill::clock::Instant, EntryNumber)>,
    /// The pill whose style the last click turned, and its look before,
    /// so a double click can put it back.
    pub(super) last_cycle: Option<(EntryNumber, ItemKind)>,
    /// The Weather button's lookup.
    weather: areas_geo::WeatherFetch,
    /// A line under the canvas: a failed render or save.
    pub(super) note: Option<String>,
    /// The clips on the canvas loop from here.
    opened_at: quill::clock::Instant,
    /// A GIF picked before its file was here.
    gif_wait: clips::GifWait,
}

impl StoryEditor {
    pub(super) fn new(composer_id: u64, pixels: RgbaImage) -> Self {
        let preview = Arc::new(enhance::preview_pixels(&pixels));
        let mut scene = StoryScene::new();
        scene.background = enhance::dominant_background(&preview);
        let (opened_as, _) = scene.to_draft();
        Self {
            composer_id,
            photo: Photo {
                pixels: Arc::new(pixels),
                preview,
                shown: None,
            },
            video: None,
            scene,
            opened_as,
            assets: Assets::default(),
            cache: DisplayCache::default(),
            mode: Mode::Transform,
            gesture: Gesture::Idle,
            selection: Vec::new(),
            text: TextEdit::None,
            text_cursor: 0,
            text_prefs: TextPrefs::default(),
            brushes: Brushes::default(),
            guides: Vec::new(),
            panel: Panel::None,
            stage: Stage::Editing,
            enhance_label: EnhanceLabel::Hidden,
            work_dir: quill::scratch::temp_work_dir("quill-story-editor"),
            canvas_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
            last_press: None,
            last_cycle: None,
            weather: areas_geo::WeatherFetch::Idle,
            note: None,
            opened_at: quill::clock::Instant::now(),
            gif_wait: clips::GifWait::Idle,
        }
    }

    /// A video story: the clip's still is the picture, the first minute is
    /// kept.
    fn new_video(composer_id: u64, opened: video::OpenedVideo, path: PathBuf) -> Self {
        let mut editor = Self::new(composer_id, opened.still);
        editor.scene.edits.video = Some(quill::story_video::VideoTrim::opening(
            opened.info.duration_ms,
        ));
        editor.opened_as = editor.scene.to_draft().0;
        editor.video = Some(video::StoryVideo::new(path, opened.info));
        editor
    }

    /// The photo's size after the quarter turns.
    pub(super) fn turned_size(&self) -> (f64, f64) {
        let (w, h) = self.photo.pixels.dimensions();
        if self.scene.edits.angle % 180 == 90 {
            (f64::from(h), f64::from(w))
        } else {
            (f64::from(w), f64::from(h))
        }
    }

    /// Where the photo sits on the canvas.
    pub(super) fn media_rect(&self) -> Rect {
        self.scene
            .edits
            .canvas_rect
            .unwrap_or_else(|| self.fitted_rect())
    }

    pub(super) fn fitted_rect(&self) -> Rect {
        let (w, h) = self.turned_size();
        quill::story_scene::geometry::fitted_media_rect(w, h)
    }

    /// Anything to lose on Cancel: the scene, the photo's edits or the
    /// caption differ from the opening (the caller adds the caption).
    pub(super) fn changed(&self) -> bool {
        self.scene.to_draft().0 != self.opened_as
    }

    /// Rotate the photo a quarter turn clockwise; its placement goes back
    /// to fitting the canvas, as tdesktop re-fits on a turn.
    pub(super) fn rotate(&mut self) {
        self.scene.edits.rotate();
        self.scene.edits.canvas_rect = None;
        self.photo.shown = None;
        self.orient_video();
    }

    pub(super) fn flip(&mut self) {
        self.scene.edits.flipped = !self.scene.edits.flipped;
        self.photo.shown = None;
        self.orient_video();
    }

    /// Enter Paint mode, keeping the scene to go back to.
    pub(super) fn enter_paint(&mut self) {
        if self.mode.is_paint() {
            return;
        }
        self.mode = Mode::Paint {
            saved: Box::new(self.scene.clone()),
            tool: PaintTool::Draw,
        };
        self.gesture = Gesture::Idle;
    }

    /// Paint's Done: keep everything.
    pub(super) fn keep_paint(&mut self) {
        self.finish_text(true);
        self.mode = Mode::Transform;
        self.end_paint_state();
    }

    /// Paint's Cancel: the scene goes back to how Paint found it.
    pub(super) fn cancel_paint(&mut self) {
        self.finish_text(false);
        if let Mode::Paint { saved, .. } = std::mem::replace(&mut self.mode, Mode::Transform) {
            self.scene = *saved;
        }
        self.end_paint_state();
    }

    fn end_paint_state(&mut self) {
        self.gesture = Gesture::Idle;
        self.selection.clear();
        // The video is unlocked only as the one selection, in Paint.
        self.lock_video();
        self.guides.clear();
        if self.panel != Panel::Period {
            self.panel = Panel::None;
        }
    }

    /// Select only `number`.
    /// Select only `number`; the video locks again, as it does whenever
    /// something else is picked.
    pub(super) fn select(&mut self, number: EntryNumber) {
        self.selection = vec![number];
        self.lock_video();
    }

    /// The selected items that are still on the canvas.
    pub(super) fn selected(&self) -> Vec<EntryNumber> {
        self.selection
            .iter()
            .copied()
            .filter(|number| self.scene.item(*number).is_some())
            .collect()
    }

    /// Add an item in the middle of the canvas, selected (stickers,
    /// emoji, pictures). Opens Paint if needed, as tdesktop's panel picks
    /// do.
    pub(super) fn add_centered(&mut self, kind: ItemKind, aspect: f64, width: f64) -> EntryNumber {
        self.enter_paint();
        let rect = self.media_rect();
        let center = (
            (rect.x + rect.w / 2.0).clamp(0.0, quill::story_scene::CANVAS_WIDTH),
            (rect.y + rect.h / 2.0).clamp(0.0, quill::story_scene::CANVAS_HEIGHT),
        );
        let placement = Placement::centered(center.0, center.1, width, aspect, 0.0);
        let number = self.scene.add(Item { placement, kind });
        self.select(number);
        number
    }

    /// Delete the selection (not undoable, as in tdesktop).
    pub(super) fn delete_selected(&mut self) {
        for number in self.selected() {
            self.scene.remove(number);
        }
        self.selection.clear();
        self.gesture = Gesture::Idle;
    }

    pub(super) fn duplicate_selected(&mut self) {
        let copies: Vec<EntryNumber> = self
            .selected()
            .into_iter()
            .filter_map(|number| self.scene.duplicate(number))
            .collect();
        if !copies.is_empty() {
            self.selection = copies;
        }
    }

    /// Ctrl+] / Ctrl+[ on the selection.
    pub(super) fn step_z(&mut self, up: bool) {
        for number in self.selected() {
            self.scene.swap_z(number, up);
        }
    }

    /// Flip the selection (menu or Ctrl+S with a selection).
    pub(super) fn flip_selected(&mut self) {
        let before: Vec<(EntryNumber, Placement)> = self
            .selected()
            .into_iter()
            .filter_map(|number| {
                let item = self.scene.item(number)?;
                item.kind.flippable().then_some((number, item.placement))
            })
            .collect();
        for (number, placement) in &before {
            let mut flipped = *placement;
            flipped.flipped = !flipped.flipped;
            self.scene.set_placement(*number, flipped);
        }
        self.scene.commit_placements(&before);
    }

    pub(super) fn undo(&mut self) {
        if matches!(self.text, TextEdit::None) {
            self.scene.undo();
            self.selection.clear();
        }
    }

    pub(super) fn redo(&mut self) {
        if matches!(self.text, TextEdit::None) {
            self.scene.redo();
            self.selection.clear();
        }
    }

    /// Set the colour of what is being worked on: the text being typed,
    /// the selected texts and shapes, and the brush.
    pub(super) fn set_color(&mut self, color: quill::story_scene::Rgba) {
        self.brushes.set_color(color);
        if let TextEdit::Typing { item, .. } = &mut self.text {
            item.color = color;
            self.text_prefs.color = color;
            return;
        }
        for number in self.selected() {
            if let Some(item) = self.scene.item_mut(number) {
                match &mut item.kind {
                    ItemKind::Text(text) => {
                        text.color = color;
                        self.text_prefs.color = color;
                    }
                    ItemKind::Shape(shape) => shape.color = color,
                    _ => {}
                }
            }
        }
    }

    /// The Esc key, innermost first: the text being typed, a panel, an
    /// armed shape, the selection, Paint. `false` when there was nothing
    /// to back out of (Transform asks to close).
    pub(super) fn escape(&mut self) -> bool {
        if !matches!(self.text, TextEdit::None) {
            self.finish_text(false);
            return true;
        }
        if self.panel != Panel::None {
            self.panel = Panel::None;
            return true;
        }
        if let Mode::Paint { tool, .. } = &mut self.mode {
            if matches!(tool, PaintTool::Shape { .. }) {
                *tool = PaintTool::Draw;
                return true;
            }
            if !self.selection.is_empty() {
                self.selection.clear();
                return true;
            }
            self.cancel_paint();
            return true;
        }
        false
    }

    /// Keep pixels made here under `file`: in memory for drawing, and on
    /// disk for a draft to copy (best effort; the post draws from memory).
    pub(super) fn keep_file(&mut self, file: quill::story_scene::SceneFile, pixels: RgbaImage) {
        let _ = std::fs::create_dir_all(&self.work_dir);
        let _ = pixels.save_with_format(&file.0, image::ImageFormat::Png);
        self.assets.files.insert(file, Arc::new(pixels));
    }

    /// Item numbers on the canvas, for the cache.
    pub(super) fn trim_cache(&mut self) {
        let alive: Vec<EntryNumber> = self.scene.items().into_iter().map(|(n, _)| n).collect();
        self.cache.retain(&alive);
    }
}

/// The photo decoded for the editor, with its EXIF turn applied.
pub(super) fn load_photo(path: &std::path::Path) -> Option<RgbaImage> {
    let decoded = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut decoder = decoded.into_decoder().ok()?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Some(image.to_rgba8())
}
