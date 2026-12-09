//! GIFs on the canvas (tdesktop's editor GIF tab: a pick becomes a
//! looping video item). The editor loops small frames cut from the clip,
//! turned and stacked like any picture; the post loops the clip itself.
#![deny(clippy::indexing_slicing)]

use super::StoryEditor;
use super::raster::LoopFrames;
use crate::ui::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use image::RgbaImage;
use quill::ids::FileId;
use quill::lang::{keys, tr};
use quill::story_scene::{ItemKind, SceneFile, VideoItem};
use quill::video_edit::VideoSource;
use std::path::PathBuf;
use std::sync::Arc;

/// The editor's frames: at most this many pixels on a side, this many a
/// second, from this much of the clip. The canvas shows a clip at about
/// this size on a Retina screen; a square clip keeps about 25 MB of frames,
/// one copy per file however often it is placed. The post loops the clip
/// itself at full size.
const FRAME_EDGE: u32 = 320;
const FRAME_RATE: u32 = 12;
const LOOP_MS: i64 = 5_000;

/// A GIF picked in the panel before its file was downloaded: placed when
/// the file lands, dropped by another pick or with the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GifWait {
    Idle,
    Downloading(FileId),
}

/// A clip read for the canvas.
pub(super) struct CutClip {
    info: VideoSource,
    frames: Vec<RgbaImage>,
}

impl CutClip {
    pub(super) fn info(&self) -> &VideoSource {
        &self.info
    }
}

/// Probe `path` and cut its frames. Blocks; call it off the UI thread.
pub(super) fn cut_clip(path: &std::path::Path) -> Option<CutClip> {
    let info = quill::video_edit::probe_source(path)?;
    let frames = quill::story_video::loop_frames(path, FRAME_EDGE, FRAME_RATE, LOOP_MS).ok()?;
    Some(CutClip { info, frames })
}

impl StoryEditor {
    /// A GIF placed as a looping video item in the middle.
    pub(super) fn place_clip(&mut self, path: PathBuf, clip: CutClip) {
        let file = SceneFile(path.to_string_lossy().into_owned());
        let Some(first) = clip.frames.first().cloned() else {
            return;
        };
        let kind = ItemKind::Video(VideoItem {
            file: file.clone(),
            duration_ms: clip.info.duration_ms,
            round: false,
            background: false,
            locked: false,
            has_audio: false,
            from_ms: 0,
            till_ms: clip.info.duration_ms,
            volume: 0.0,
        });
        self.place_picture(kind, &first);
        self.keep_clip(file, clip);
    }

    /// The clip's frames, for its items to loop.
    pub(super) fn keep_clip(&mut self, file: SceneFile, clip: CutClip) {
        if let Some(first) = clip.frames.first() {
            self.assets
                .files
                .insert(file.clone(), Arc::new(first.clone()));
        }
        self.assets.clips.insert(
            file,
            Arc::new(LoopFrames {
                frames: clip.frames.into_iter().map(Arc::new).collect(),
                frame_ms: i64::from(1000 / FRAME_RATE),
            }),
        );
    }

    fn has_clips(&self) -> bool {
        !self.assets.clips.is_empty()
            && self
                .scene
                .items()
                .iter()
                .any(|(_, item)| matches!(&item.kind, ItemKind::Video(video) if !video.background))
    }
}

impl QuillApp {
    /// A GIF picked in the panel. `true` when it went to the editor; one
    /// not downloaded yet is fetched first.
    pub(in crate::ui) fn route_story_editor_gif(
        &mut self,
        file_id: FileId,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.story_editor_panel_active() {
            return false;
        }
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return false;
        };
        // The panel is choosing a reaction: a GIF is not one.
        if matches!(editor.panel, super::Panel::Reaction(_)) {
            return true;
        }
        editor.panel = super::Panel::None;
        self.close_media_panel(cx);
        match self.downloaded_gif(file_id) {
            Some(path) => {
                self.set_gif_wait(GifWait::Idle);
                self.place_story_clip(path, cx);
            }
            None => {
                if let Some(live) = self.live.as_mut() {
                    let _ = live.driver.download_file(file_id, 16);
                }
                self.set_gif_wait(GifWait::Downloading(file_id));
                self.set_note(StatusNote::silent(tr(keys::Q_MISC_DOWNLOADING)));
            }
        }
        cx.notify();
        true
    }

    fn set_gif_wait(&mut self, wait: GifWait) {
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.gif_wait = wait;
        }
    }

    /// The GIF's file, when it is on disk.
    fn downloaded_gif(&self, file_id: FileId) -> Option<PathBuf> {
        let roots = self.media_display_roots();
        self.session()
            .and_then(|session| {
                session
                    .media
                    .files
                    .get(&file_id.0)?
                    .usable_path()
                    .map(str::to_string)
            })
            .and_then(|path| quill::local_path::sandboxed_display_path(&path, &roots))
    }

    /// The GIF waited for landed: place it.
    fn gif_wait_upkeep(&mut self, cx: &mut Context<Self>) {
        let Some(GifWait::Downloading(file_id)) =
            self.stories.editor.as_deref().map(|editor| editor.gif_wait)
        else {
            return;
        };
        if let Some(path) = self.downloaded_gif(file_id) {
            self.set_gif_wait(GifWait::Idle);
            self.place_story_clip(path, cx);
        }
    }

    /// Cut `path` off the UI thread and place it on the editor that asked.
    pub(super) fn place_story_clip(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let asked = self.stories.composer.id;
        let source = path.clone();
        self.run_off_ui_scoped_then(
            move || cut_clip(&source),
            move |this, clip, cx| {
                let editor = this
                    .stories
                    .editor
                    .as_deref_mut()
                    .filter(|editor| editor.composer_id == asked);
                match (editor, clip) {
                    (Some(editor), Some(clip)) => editor.place_clip(path, clip),
                    (Some(_), None) => {
                        this.set_note(StatusNote::error(tr(keys::Q_AV_QUILL_CANT_PLAY_THIS_VIDEO)))
                    }
                    (None, _) => {}
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Each frame while clips are on the canvas and the editor is in
    /// front: move the loop clock and ask for the next frame. With no
    /// editor left, a round recording for it is cancelled.
    pub(in crate::ui) fn story_clips_upkeep(&mut self, cx: &mut Context<Self>) {
        if self.stories.editor.is_none() {
            // The editor went (closed, posted, its screen gone): a round
            // video recording for it stops with it.
            self.end_story_round(cx);
            return;
        }
        if !self.story_editor_in_front() {
            return;
        }
        self.gif_wait_upkeep(cx);
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        if !editor.has_clips() {
            return;
        }
        editor.assets.clock_ms = editor.opened_at.elapsed().as_millis() as i64;
        self.request_animation_tick(FRAME_RATE, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::story_editor::compose::StoryOutput;
    use core::prelude::v1::test;

    fn gif() -> CutClip {
        CutClip {
            info: VideoSource {
                duration_ms: 2_000,
                width: 40,
                height: 20,
                ..VideoSource::default()
            },
            frames: (0..3u8)
                .map(|shade| RgbaImage::from_pixel(40, 20, image::Rgba([shade, 0, 0, 255])))
                .collect(),
        }
    }

    #[test]
    fn a_gif_loops_on_the_canvas_and_makes_the_story_a_video() {
        let mut editor = StoryEditor::new(
            1,
            RgbaImage::from_pixel(64, 128, image::Rgba([40, 80, 120, 255])),
        );
        assert!(matches!(editor.output(0), StoryOutput::Photo(_)));
        editor.place_clip(PathBuf::from("gif.mp4"), gif());
        assert!(editor.has_clips());
        assert!(matches!(editor.output(0), StoryOutput::Video(_)));
        let (_, item) = editor.scene.items().into_iter().last().expect("the GIF");
        let item = item.clone();
        let shade = |editor: &StoryEditor| {
            editor
                .assets
                .clip_frame(&item)
                .and_then(|(_, frame)| frame.get_pixel_checked(0, 0).map(|pixel| pixel.0[0]))
        };
        assert_eq!(shade(&editor), Some(0));
        editor.assets.clock_ms = i64::from(1000 / FRAME_RATE) * 4;
        assert_eq!(shade(&editor), Some(1), "the loop wraps");
    }
}
