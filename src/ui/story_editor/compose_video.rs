//! A story that plays: the picked video under everything, or a photo
//! story with GIFs or round videos on it. The items are cut into runs at
//! each clip (tdesktop `ComposeAnimatedJob`): every run bakes into one
//! clear picture, every clip loops in its place, and `quill::story_video`
//! stacks them into the MP4.
#![deny(clippy::indexing_slicing)]

use super::StoryEditor;
use super::compose::{ComposeJob, StoryOutput, encode_png};
use quill::story_scene::{Item, ItemKind, Rect};
use quill::story_video::{
    BackgroundClip, ClipLayer, Layer, OUTPUT_WIDTH, StoryVideoJob, VideoTrim, posts_as_is,
};
use quill::video_edit::VideoSource;
use std::path::{Path, PathBuf};

/// The picked video, as the editor leaves it.
pub(super) struct BackgroundSource {
    source: PathBuf,
    info: VideoSource,
    trim: VideoTrim,
    turns: u8,
    flipped: bool,
}

/// A video story to write.
pub(super) struct VideoComposeJob {
    pictures: ComposeJob,
    background: Option<BackgroundSource>,
    fitted: Rect,
    min_length_ms: i64,
}

/// The looping clip of a GIF or round video item.
fn clip_layer(item: &Item) -> Option<ClipLayer> {
    let ItemKind::Video(video) = &item.kind else {
        return None;
    };
    if video.background {
        return None;
    }
    let kept = video.till_ms - video.from_ms;
    let loop_ms = if kept > 0 { kept } else { video.duration_ms };
    Some(ClipLayer {
        source: PathBuf::from(&video.file.0),
        loop_ms: loop_ms.max(1),
        center: (item.placement.x, item.placement.y),
        size: item.placement.size(),
        rotation: item.placement.rotation,
        flipped: item.placement.flipped,
        round: video.round,
        volume: if video.has_audio { video.volume } else { 0.0 },
    })
}

impl VideoComposeJob {
    /// Write the story as `name` in `dir` (the picked clip itself when it
    /// can go out as it is). Blocks; call it off the UI thread.
    pub(super) fn write(&self, dir: &Path, name: &str) -> Option<PathBuf> {
        std::fs::create_dir_all(dir).ok()?;
        let stem = name.trim_end_matches(".mp4");
        let mut pictures = Vec::new();
        let mut save = |image: &image::RgbaImage| -> Option<PathBuf> {
            let path = dir.join(format!("{stem}-{}.png", pictures.len()));
            std::fs::write(&path, encode_png(image)?).ok()?;
            pictures.push(path.clone());
            Some(path)
        };
        let under = save(
            &self
                .pictures
                .draw_base(OUTPUT_WIDTH, self.background.is_none())?,
        )?;
        let mut layers = Vec::new();
        let mut run: Vec<Item> = Vec::new();
        for item in self.pictures.items() {
            match clip_layer(item) {
                Some(clip) => {
                    if let Some(drawn) = self.pictures.draw_run(OUTPUT_WIDTH, &run) {
                        layers.push(Layer::Picture(save(&drawn)?));
                    }
                    run.clear();
                    layers.push(Layer::Clip(clip));
                }
                None => run.push(item.clone()),
            }
        }
        if let Some(drawn) = self.pictures.draw_run(OUTPUT_WIDTH, &run) {
            layers.push(Layer::Picture(save(&drawn)?));
        }
        let job = StoryVideoJob {
            under,
            background: self.background.as_ref().map(|clip| BackgroundClip {
                source: clip.source.clone(),
                info: clip.info,
                trim: clip.trim,
                turns: clip.turns,
                flipped: clip.flipped,
                rect: self.pictures.media_rect(),
            }),
            layers,
            min_length_ms: self.min_length_ms,
        };
        let written = match &job.background {
            Some(clip) if posts_as_is(&job, self.fitted) => Some(clip.source.clone()),
            _ => job
                .compose(dir, name)
                .map_err(|error| eprintln!("quill: story video: {error}"))
                .ok(),
        };
        for picture in pictures {
            let _ = std::fs::remove_file(picture);
        }
        written
    }
}

impl StoryEditor {
    /// What "Next" and Save to File write: a video when the story has a
    /// video or a clip on it, else the picture.
    /// What Next writes; `music_ms` is the picked track's length, which
    /// a story of clips lasts at least.
    pub(super) fn output(&self, music_ms: i64) -> StoryOutput {
        let pictures = self.compose_job();
        let background = match (&self.video, self.scene.edits.video) {
            (Some(video), Some(trim)) => {
                let (turns, flipped) = self.video_orientation();
                Some(BackgroundSource {
                    source: video.path.clone(),
                    info: video.info,
                    trim: trim.clamped(video.info.duration_ms),
                    turns,
                    flipped,
                })
            }
            _ => None,
        };
        if background.is_none() && !self.scene.is_animated() {
            return StoryOutput::Photo(pictures);
        }
        StoryOutput::Video(VideoComposeJob {
            pictures,
            background,
            fitted: self.fitted_rect(),
            min_length_ms: music_ms,
        })
    }
}
