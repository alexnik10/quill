//! A video story out of the editor (tdesktop `ComposeAnimatedJob` for a
//! story with a background video): the picked clip, trimmed to its kept
//! range (60 s at most), turned and flipped, scaled and placed where the
//! editor shows it on a 720 x 1280 canvas over the backdrop picture, with
//! the baked items as one picture on top, and its sound at the chosen
//! volume. One ffmpeg run writes the H.264 MP4.
#![deny(clippy::indexing_slicing)]

use crate::story_scene::{CANVAS_HEIGHT, CANVAS_WIDTH, Rect};
use crate::video_edit::{VideoSource, turn_filters};
use std::path::{Path, PathBuf};

/// tdesktop's video story size (`api_stories.h`).
pub const OUTPUT_WIDTH: u32 = 720;
pub const OUTPUT_HEIGHT: u32 = 1280;
/// A story video plays at most this long.
pub const MAX_LENGTH_MS: i64 = 60_000;

/// The kept range of the clip and its volume (0..=1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoTrim {
    pub from_ms: i64,
    pub till_ms: i64,
    pub volume: f64,
}

impl VideoTrim {
    /// The first minute (or all of a shorter clip) at full volume, as
    /// tdesktop opens a video.
    pub fn opening(duration_ms: i64) -> Self {
        Self {
            from_ms: 0,
            till_ms: duration_ms.clamp(0, MAX_LENGTH_MS),
            volume: 1.0,
        }
    }

    pub fn length_ms(&self) -> i64 {
        (self.till_ms - self.from_ms).max(0)
    }

    /// Inside the clip and never longer than a story may be.
    pub fn clamped(self, duration_ms: i64) -> Self {
        let from_ms = self.from_ms.clamp(0, duration_ms.max(0));
        let till_ms = self
            .till_ms
            .clamp(from_ms, duration_ms.max(from_ms))
            .min(from_ms + MAX_LENGTH_MS);
        Self {
            from_ms,
            till_ms,
            volume: self.volume.clamp(0.0, 1.0),
        }
    }
}

/// Everything one compose needs, owned so it runs off the UI thread.
#[derive(Debug, Clone)]
pub struct StoryVideoJob {
    pub source: PathBuf,
    pub info: VideoSource,
    pub trim: VideoTrim,
    /// Quarter turns clockwise, then the mirror.
    pub turns: u8,
    pub flipped: bool,
    /// Where the turned clip sits, in canvas pixels (1080 x 1920).
    pub rect: Rect,
    /// The backdrop at the output size (PNG).
    pub under: PathBuf,
    /// The baked items at the output size (PNG with alpha), if any.
    pub over: Option<PathBuf>,
}

fn even(value: f64) -> i64 {
    ((value.round() as i64) / 2 * 2).max(2)
}

fn seconds(ms: i64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

impl StoryVideoJob {
    /// The ffmpeg arguments that write the story to `output`.
    pub fn args(&self, output: &Path) -> Vec<String> {
        let k = f64::from(OUTPUT_WIDTH) / CANVAS_WIDTH;
        let (w, h) = (even(self.rect.w * k), even(self.rect.h * k));
        let (x, y) = (
            (self.rect.x * k).round() as i64,
            (self.rect.y * k).round() as i64,
        );
        let length = self.trim.length_ms().max(1);
        let mut args: Vec<String> = vec!["-y".into(), "-loop".into(), "1".into(), "-i".into()];
        args.push(self.under.to_string_lossy().into_owned());
        args.extend(["-ss".into(), seconds(self.trim.from_ms), "-t".into()]);
        args.push(seconds(length));
        args.push("-i".into());
        args.push(self.source.to_string_lossy().into_owned());
        if let Some(over) = &self.over {
            args.extend(["-loop".into(), "1".into(), "-i".into()]);
            args.push(over.to_string_lossy().into_owned());
        }
        let mut clip = turn_filters(self.turns, self.flipped);
        clip.push(format!("scale={w}:{h}"));
        let mut graph = format!(
            "[0:v]scale={OUTPUT_WIDTH}:{OUTPUT_HEIGHT},setsar=1[bg];[1:v]{}[clip];\
             [bg][clip]overlay={x}:{y}:shortest=1[placed]",
            clip.join(",")
        );
        if self.over.is_some() {
            graph.push_str(";[placed][2:v]overlay=0:0[top];[top]format=yuv420p[v]");
        } else {
            graph.push_str(";[placed]format=yuv420p[v]");
        }
        let sound = self.info.has_audio && self.trim.volume > 0.0;
        if sound {
            graph.push_str(&format!(";[1:a]volume={:.3}[a]", self.trim.volume));
        }
        args.extend(["-filter_complex".into(), graph, "-map".into(), "[v]".into()]);
        if sound {
            args.extend(["-map".into(), "[a]".into()]);
        } else {
            args.push("-an".into());
        }
        args.extend(["-t".into(), seconds(length)]);
        args.extend(
            [
                "-r", "30", "-c:v", "libx264", "-preset", "veryfast", "-crf", "23",
            ]
            .map(String::from),
        );
        if sound {
            args.extend(["-c:a", "aac", "-b:a", "128k"].map(String::from));
        }
        args.extend(["-movflags".into(), "+faststart".into()]);
        args.push(output.to_string_lossy().into_owned());
        args
    }

    /// Write the story into `dir`. Blocks; call it off the UI thread.
    pub fn compose(&self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(dir).map_err(|_| {
            crate::lang::tr(crate::lang::keys::Q_MEDIA_COULD_NOT_RENDER).to_string()
        })?;
        let output = dir.join(name);
        let args = self.args(&output);
        crate::video_edit::run_h264(&args, OUTPUT_WIDTH * OUTPUT_HEIGHT, self.trim.length_ms())?;
        Ok(output)
    }
}

/// The clip may go out as it is: not turned, moved or drawn on, kept
/// whole, at most a minute, an MP4 already in story shape (tdesktop posts
/// an untouched fitting video as is).
pub fn posts_as_is(job: &StoryVideoJob, fitted: Rect, path: &Path) -> bool {
    let mp4 = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"));
    let aspect = f64::from(job.info.width) / f64::from(job.info.height.max(1));
    let story_shaped = (aspect - CANVAS_WIDTH / CANVAS_HEIGHT).abs() < 0.01;
    mp4 && story_shaped
        && job.over.is_none()
        && job.turns == 0
        && !job.flipped
        && job.rect == fitted
        && job.trim.from_ms == 0
        && job.trim.till_ms >= job.info.duration_ms
        && job.info.duration_ms <= MAX_LENGTH_MS
        && (job.trim.volume - 1.0).abs() < f64::EPSILON
}

#[cfg(test)]
#[path = "story_video_tests.rs"]
mod tests;
