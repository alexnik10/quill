//! The story editor in the app: opening it on a picked photo or video, the pointer
//! and keys, the text field behind the text tool, "Next" to the send box
//! and back, Save to File, and Cancel with its discard prompt.
#![deny(clippy::indexing_slicing)]

use super::compose::StoryOutput;
use super::input::{KeyOutcome, Pointer, PressOutcome};
use super::{Panel, Stage, StoryEditor, TextEdit};
use crate::ui::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::clock::Instant;
use quill::lang::{keys, tr};
use std::path::PathBuf;

/// What became of a render.
enum Rendered {
    Written(PathBuf),
    Failed,
}

/// A number for each rendered story file, so a render never overwrites one
/// a post is still uploading.
fn next_render_number() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl QuillApp {
    fn story_editor_mut(&mut self) -> Option<&mut StoryEditor> {
        self.stories.editor.as_deref_mut()
    }

    /// A photo or video picked for a new story opens the editor on it.
    /// `false` when it is neither. A video this build can't read (no
    /// ffmpeg) goes to the send box as it is.
    pub(in crate::ui) fn open_story_editor(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> bool {
        use quill::story_composer::StoryMediaKind;
        let asked = self.stories.composer.id;
        match StoryMediaKind::detect(&path.to_string_lossy()) {
            StoryMediaKind::Photo => self.run_off_ui_scoped_then(
                move || super::load_photo(&path),
                move |this, pixels, cx| {
                    if this.stories.composer.id != asked || !this.stories.composer.is_open() {
                        return;
                    }
                    match pixels {
                        Some(pixels) => {
                            this.stories.editor = Some(Box::new(StoryEditor::new(asked, pixels)));
                        }
                        None => {
                            this.set_note(StatusNote::error(tr(keys::Q_STORY_EDITOR_PHOTO_FAILED)))
                        }
                    }
                    cx.notify();
                },
                cx,
            ),
            StoryMediaKind::Video => {
                let reading = path.clone();
                self.run_off_ui_scoped_then(
                    move || super::video::open_video(&reading),
                    move |this, opened, cx| {
                        if this.stories.composer.id != asked || !this.stories.composer.is_open() {
                            return;
                        }
                        match opened {
                            Some(opened) => {
                                this.stories.editor =
                                    Some(Box::new(StoryEditor::new_video(asked, opened, path)));
                                this.start_story_video(cx);
                            }
                            None => {
                                this.stories.composer.pick_media(&path);
                            }
                        }
                        cx.notify();
                    },
                    cx,
                );
            }
            StoryMediaKind::Unknown => return false,
        }
        true
    }

    /// The editor is up and not hidden behind the send box.
    pub(in crate::ui) fn story_editor_in_front(&self) -> bool {
        self.stories
            .editor
            .as_ref()
            .is_some_and(|editor| !matches!(editor.stage, Stage::Sending))
    }

    /// Close the editor and the composer it belongs to.
    pub(in crate::ui) fn close_story_editor(&mut self, cx: &mut Context<Self>) {
        self.stories.editor = None;
        self.end_story_composer(cx);
    }

    fn canvas_pointer(&self, position: Point<Pixels>, shift: bool) -> Option<Pointer> {
        let editor = self.stories.editor.as_ref()?;
        let view = super::canvas::CanvasView {
            bounds: editor.canvas_bounds.get()?,
        };
        Some(Pointer {
            at: view.to_canvas(position),
            zoom: view.zoom(),
            shift,
            now: Instant::now(),
        })
    }

    pub(in crate::ui) fn story_editor_press(
        &mut self,
        position: Point<Pixels>,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pointer) = self.canvas_pointer(position, shift) else {
            return;
        };
        let Some(editor) = self.story_editor_mut() else {
            return;
        };
        let typing = !matches!(editor.text, TextEdit::None);
        let outcome = editor.press(pointer);
        match outcome {
            PressOutcome::EditText => self.focus_story_text(window, cx),
            PressOutcome::EditArea(number) => self.edit_story_area(number, window, cx),
            PressOutcome::Nothing => {
                if typing {
                    self.focus_story_editor(window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn story_editor_drag(
        &mut self,
        position: Point<Pixels>,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pointer) = self.canvas_pointer(position, shift) else {
            return;
        };
        if let Some(editor) = self.story_editor_mut()
            && !matches!(editor.gesture, super::Gesture::Idle)
        {
            editor.drag(pointer);
            cx.notify();
        }
    }

    pub(in crate::ui) fn story_editor_release(
        &mut self,
        position: Point<Pixels>,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pointer) = self.canvas_pointer(position, shift) else {
            return;
        };
        if let Some(editor) = self.story_editor_mut()
            && !matches!(editor.gesture, super::Gesture::Idle)
        {
            editor.release(pointer);
            editor.trim_cache();
            cx.notify();
        }
    }

    pub(in crate::ui) fn story_editor_wheel(
        &mut self,
        position: Point<Pixels>,
        delta: f64,
        zoom_key: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pointer) = self.canvas_pointer(position, false) else {
            return;
        };
        if let Some(editor) = self.story_editor_mut() {
            editor.wheel(pointer.at, delta, zoom_key, pointer.now);
            cx.notify();
        }
    }

    /// A key on the editor's layer while no field has focus.
    pub(in crate::ui) fn story_editor_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        let command = keystroke.modifiers.secondary(cx);
        let key = keystroke
            .key_char
            .as_deref()
            .filter(|_| !command)
            .unwrap_or(keystroke.key.as_str())
            .to_lowercase();
        let Some(editor) = self.story_editor_mut() else {
            return false;
        };
        let outcome = editor.key(&key, command, keystroke.modifiers.shift);
        match outcome {
            KeyOutcome::Ignored => return false,
            KeyOutcome::Handled => {}
            KeyOutcome::Next => self.story_editor_next(cx),
            KeyOutcome::Cancel => self.story_editor_cancel(cx),
            KeyOutcome::Save => self.story_editor_save(cx),
            KeyOutcome::StartText => self.focus_story_text(window, cx),
        }
        cx.notify();
        true
    }

    /// The text tool's button: a new text in the middle, typed into.
    pub(in crate::ui) fn story_editor_new_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.story_editor_mut() {
            editor.start_new_text();
            self.focus_story_text(window, cx);
            cx.notify();
        }
    }

    /// Give the hidden text field the text being typed and focus it.
    fn focus_story_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = match self.stories.editor.as_ref().map(|editor| &editor.text) {
            Some(TextEdit::Typing { item, .. }) => item.text.clone(),
            _ => return,
        };
        self.stories.editor_text.update(cx, |input, cx| {
            input.set_value(&value, window, cx);
            input.focus(window, cx);
        });
        if let Some(editor) = self.story_editor_mut() {
            editor.text_cursor = value.chars().count();
        }
    }

    fn focus_story_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.stories.editor_focus, cx);
    }

    /// The hidden text field changed: the text on the canvas follows.
    pub(in crate::ui) fn story_editor_typed(&mut self, cx: &mut Context<Self>) {
        let input = self.stories.editor_text.read(cx);
        let value = input.value().to_string();
        let cursor = value
            .get(..input.cursor().min(value.len()))
            .map_or(0, |before| before.chars().count());
        if let Some(editor) = self.story_editor_mut()
            && !matches!(editor.text, TextEdit::None)
        {
            editor.type_text(&value);
            editor.text_cursor = cursor;
            cx.notify();
        }
    }

    /// Paint's Done, or Esc / a click outside while typing: the text field
    /// gives focus back to the layer.
    pub(in crate::ui) fn story_editor_end_text(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.story_editor_mut() {
            editor.finish_text(keep);
        }
        self.focus_story_editor(window, cx);
        cx.notify();
    }

    /// Cancel in Transform: ask before dropping changes (tdesktop
    /// `ShowDiscardStoryPrompt`).
    pub(in crate::ui) fn story_editor_cancel(&mut self, cx: &mut Context<Self>) {
        let caption = !self
            .stories
            .composer_caption
            .read(cx)
            .value()
            .trim()
            .is_empty();
        let Some(editor) = self.story_editor_mut() else {
            return;
        };
        if editor.changed() || caption {
            editor.panel = Panel::Discard;
            cx.notify();
        } else {
            self.close_story_editor(cx);
        }
    }

    /// "Next": render the story off the UI thread, then show the send box
    /// with it.
    pub(in crate::ui) fn story_editor_next(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.stories.editor.as_ref() else {
            return;
        };
        if !matches!(editor.stage, Stage::Editing) {
            return;
        }
        let output = editor.output(self.story_music_ms());
        let dir = editor.work_dir.clone();
        let asked = editor.composer_id;
        let task = self.run_off_ui_scoped_task(
            move || {
                let written = match output {
                    StoryOutput::Photo(job) => {
                        let (width, _) = job.output_size();
                        job.draw(width)
                            .and_then(|image| super::compose::encode_jpeg(&image))
                            .and_then(|bytes| {
                                std::fs::create_dir_all(&dir).ok()?;
                                let path = dir.join(format!("story-{}.jpg", next_render_number()));
                                std::fs::write(&path, bytes).ok()?;
                                Some(path)
                            })
                    }
                    StoryOutput::Video(job) => {
                        job.write(&dir, &format!("story-{}.mp4", next_render_number()))
                    }
                };
                match written {
                    Some(path) => Rendered::Written(path),
                    None => Rendered::Failed,
                }
            },
            move |this, rendered, cx| this.story_editor_rendered(asked, rendered, cx),
            cx,
        );
        if let Some(editor) = self.story_editor_mut() {
            editor.finish_text(true);
            editor.stage = Stage::Composing { task };
        }
        cx.notify();
    }

    fn story_editor_rendered(&mut self, asked: u64, rendered: Rendered, cx: &mut Context<Self>) {
        let Some(editor) = self
            .stories
            .editor
            .as_deref_mut()
            .filter(|editor| editor.composer_id == asked)
        else {
            return;
        };
        if !matches!(editor.stage, Stage::Composing { .. }) {
            return;
        }
        match rendered {
            Rendered::Written(path) => {
                editor.stage = Stage::Sending;
                editor.note = None;
                let areas = quill::story_scene::areas::collect(&editor.scene);
                self.stories.composer.pick_edited(&path, areas);
            }
            Rendered::Failed => {
                editor.stage = Stage::Editing;
                editor.note = Some(tr(keys::Q_MEDIA_COULD_NOT_RENDER).to_string());
            }
        }
        cx.notify();
    }

    /// The send box's Back: the editor again, as it was.
    pub(in crate::ui) fn story_editor_back(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.story_editor_mut()
            && matches!(editor.stage, Stage::Sending)
        {
            editor.stage = Stage::Editing;
            cx.notify();
        }
    }

    /// Save to File: ask where, then write the story there as JPEG (PNG
    /// when the name says so). The editor stays open.
    pub(in crate::ui) fn story_editor_save(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.stories.editor.as_ref() else {
            return;
        };
        if !matches!(editor.stage, Stage::Editing) {
            return;
        }
        let output = editor.output(self.story_music_ms());
        let work = editor.work_dir.clone();
        let dir = quill::media_viewer::downloads_dir().unwrap_or_else(|| PathBuf::from("."));
        let name = match output {
            StoryOutput::Photo(_) => "story.jpg",
            StoryOutput::Video(_) => "story.mp4",
        };
        let picker = cx.prompt_for_new_path(&dir, Some(name));
        let task = self.spawn_scoped(cx, async move |this, cx| {
            let Ok(Ok(Some(dest))) = picker.await else {
                let _ = this.update(cx, |this, cx| this.story_editor_saved(None, cx));
                return;
            };
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let job = match output {
                        StoryOutput::Photo(job) => job,
                        StoryOutput::Video(job) => {
                            let name = format!("save-{}.mp4", next_render_number());
                            let written = job.write(&work, &name)?;
                            std::fs::copy(&written, &dest).ok()?;
                            if written.starts_with(&work) {
                                let _ = std::fs::remove_file(written);
                            }
                            return Some(());
                        }
                    };
                    let (width, _) = job.output_size();
                    let image = job.draw(width)?;
                    let png = dest
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
                    let bytes = if png {
                        super::compose::encode_png(&image)
                    } else {
                        super::compose::encode_jpeg(&image)
                    }?;
                    std::fs::write(&dest, bytes).ok()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.story_editor_saved(Some(saved.is_some()), cx)
            });
        });
        if let Some(editor) = self.story_editor_mut() {
            editor.stage = Stage::Saving { task };
        }
        cx.notify();
    }

    /// The save ended: `None` when no file was picked.
    fn story_editor_saved(&mut self, saved: Option<bool>, cx: &mut Context<Self>) {
        if let Some(editor) = self.story_editor_mut()
            && let Stage::Saving { task } = std::mem::replace(&mut editor.stage, Stage::Editing)
        {
            // This task is the one running this call: let it end.
            task.detach();
        }
        match saved {
            Some(true) => self.set_note(StatusNote::info(tr(keys::STORY_SAVE_FILE_DONE))),
            Some(false) => self.set_note(StatusNote::error(tr(keys::STORY_SAVE_FILE_FAILED))),
            None => {}
        }
        cx.notify();
    }
}
