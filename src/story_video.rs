//! A video story out of the editor (tdesktop `ComposeAnimatedJob`): the
//! backdrop, the picked clip trimmed to its kept range (60 s at most),
//! turned and placed where the editor shows it, then the items in their
//! stacking order, baked runs as pictures and GIFs or round videos as
//! looping clips, on a 720 x 1280 canvas, with the clip's sound at the
//! chosen volume. One ffmpeg run writes the H.264 MP4.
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

/// The picked clip under everything (a video story).
#[derive(Debug, Clone)]
pub struct BackgroundClip {
    pub source: PathBuf,
    pub info: VideoSource,
    pub trim: VideoTrim,
    /// Quarter turns clockwise, then the mirror.
    pub turns: u8,
    pub flipped: bool,
    /// Where the turned clip sits, in canvas pixels (1080 x 1920).
    pub rect: Rect,
}

/// A looping clip on the canvas: a GIF or a round video.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipLayer {
    pub source: PathBuf,
    /// One pass of the loop.
    pub loop_ms: i64,
    /// The item's centre and unturned size, in canvas pixels.
    pub center: (f64, f64),
    pub size: (f64, f64),
    /// Degrees, clockwise.
    pub rotation: f64,
    pub flipped: bool,
    /// Cut to a circle (a round video).
    pub round: bool,
    /// Its sound's volume (0..=1); 0 for a silent clip.
    pub volume: f64,
}

/// One layer over the base, bottom first.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    /// Baked items at the output size (PNG with alpha).
    Picture(PathBuf),
    Clip(ClipLayer),
}

/// Everything one compose needs, owned so it runs off the UI thread
/// (tdesktop `ComposeAnimatedJob`: the base, then runs of baked items
/// and the clips between them, in stacking order).
#[derive(Debug, Clone)]
pub struct StoryVideoJob {
    /// The backdrop (with the photo, for a photo story) at the output
    /// size (PNG).
    pub under: PathBuf,
    pub background: Option<BackgroundClip>,
    pub layers: Vec<Layer>,
    /// A story without a video lasts at least this long: the music's
    /// length (tdesktop counts the audio track among the loops).
    pub min_length_ms: i64,
}

/// A story made of a photo and clips lasts as long as its longest loop,
/// but at least this long.
const MIN_LENGTH_MS: i64 = 1_000;

fn even(value: f64) -> i64 {
    ((value.round() as i64) / 2 * 2).max(2)
}

fn seconds(ms: i64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

impl StoryVideoJob {
    /// How long the story plays: the kept range of its video, else its
    /// longest clip's loop (a second at least, a minute at most).
    pub fn length_ms(&self) -> i64 {
        match &self.background {
            Some(clip) => clip.trim.length_ms().max(1),
            None => self
                .layers
                .iter()
                .filter_map(|layer| match layer {
                    Layer::Clip(clip) => Some(clip.loop_ms),
                    Layer::Picture(_) => None,
                })
                .max()
                .unwrap_or(0)
                .max(self.min_length_ms)
                .clamp(MIN_LENGTH_MS, MAX_LENGTH_MS),
        }
    }

    /// The inputs whose sound plays, with their volumes: the video, then
    /// the looping clips that have sound.
    fn sounds(&self) -> Vec<(usize, f64)> {
        let mut sounds = Vec::new();
        if let Some(clip) = &self.background
            && clip.info.has_audio
            && clip.trim.volume > 0.0
        {
            sounds.push((1, clip.trim.volume));
        }
        let first_layer = 1 + usize::from(self.background.is_some());
        for (index, layer) in self.layers.iter().enumerate() {
            if let Layer::Clip(clip) = layer
                && clip.volume > 0.0
            {
                sounds.push((first_layer + index, clip.volume.min(1.0)));
            }
        }
        sounds
    }

    /// The ffmpeg arguments that write the story to `output`.
    pub fn args(&self, output: &Path) -> Vec<String> {
        let k = f64::from(OUTPUT_WIDTH) / CANVAS_WIDTH;
        let length = self.length_ms();
        let mut args: Vec<String> = vec!["-y".into(), "-loop".into(), "1".into(), "-i".into()];
        args.push(self.under.to_string_lossy().into_owned());
        let mut graph = format!("[0:v]scale={OUTPUT_WIDTH}:{OUTPUT_HEIGHT},setsar=1[s0]");
        let mut input = 1;
        let mut stage = 0;
        if let Some(clip) = &self.background {
            args.extend(["-ss".into(), seconds(clip.trim.from_ms), "-t".into()]);
            args.push(seconds(length));
            args.push("-i".into());
            args.push(clip.source.to_string_lossy().into_owned());
            let (w, h) = (even(clip.rect.w * k), even(clip.rect.h * k));
            let (x, y) = (
                (clip.rect.x * k).round() as i64,
                (clip.rect.y * k).round() as i64,
            );
            let mut filters = turn_filters(clip.turns, clip.flipped);
            filters.push(format!("scale={w}:{h}"));
            graph.push_str(&format!(
                ";[{input}:v]{}[c{input}];[s{stage}][c{input}]overlay={x}:{y}[s{}]",
                filters.join(","),
                stage + 1
            ));
            input += 1;
            stage += 1;
        }
        for layer in &self.layers {
            match layer {
                Layer::Picture(path) => {
                    args.extend(["-loop".into(), "1".into(), "-i".into()]);
                    args.push(path.to_string_lossy().into_owned());
                    graph.push_str(&format!(
                        ";[s{stage}][{input}:v]overlay=0:0[s{}]",
                        stage + 1
                    ));
                }
                Layer::Clip(clip) => {
                    args.extend(["-stream_loop".into(), "-1".into(), "-i".into()]);
                    args.push(clip.source.to_string_lossy().into_owned());
                    let (cx, cy) = (
                        (clip.center.0 * k).round() as i64,
                        (clip.center.1 * k).round() as i64,
                    );
                    graph.push_str(&format!(
                        ";[{input}:v]{}[c{input}];[s{stage}][c{input}]\
                         overlay=x={cx}-overlay_w/2:y={cy}-overlay_h/2[s{}]",
                        clip_filters(clip, k).join(","),
                        stage + 1
                    ));
                }
            }
            input += 1;
            stage += 1;
        }
        graph.push_str(&format!(";[s{stage}]format=yuv420p[v]"));
        let sounds = self.sounds();
        let mut mix = String::new();
        for (input, volume) in &sounds {
            graph.push_str(&format!(";[{input}:a]volume={volume:.3}[a{input}]"));
            mix.push_str(&format!("[a{input}]"));
        }
        let sound = !sounds.is_empty();
        if sound {
            graph.push_str(&format!(
                ";{mix}amix=inputs={}:normalize=0[a]",
                sounds.len()
            ));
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
        crate::video_edit::run_h264(&args, OUTPUT_WIDTH * OUTPUT_HEIGHT, self.length_ms())?;
        Ok(output)
    }
}

/// A clip sized, mirrored, cut round and turned like its item; the turn
/// grows the frame to the turned box, clear outside the clip.
fn clip_filters(clip: &ClipLayer, k: f64) -> Vec<String> {
    let (w, h) = (even(clip.size.0 * k), even(clip.size.1 * k));
    let mut filters = vec![format!("scale={w}:{h}"), "setsar=1".into()];
    if clip.flipped {
        filters.push("hflip".into());
    }
    filters.push("format=rgba".into());
    if clip.round {
        filters.push(
            "geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='if(lte(hypot(X-W/2,Y-H/2),W/2),255,0)'".into(),
        );
    }
    let turn = clip.rotation.rem_euclid(360.0);
    if turn > 0.01 && turn < 359.99 {
        let radians = format!("{:.6}", turn.to_radians());
        filters.push(format!(
            "rotate={radians}:c=none:ow=rotw({radians}):oh=roth({radians})"
        ));
    }
    filters
}

/// Cut up to `max_ms` of `source` into frames at most `edge` pixels on a
/// side, `fps` a second, for the editor to loop. Blocks; call it off the
/// UI thread.
#[cfg(feature = "ui")]
pub fn loop_frames(
    source: &Path,
    edge: u32,
    fps: u32,
    max_ms: i64,
) -> Result<Vec<image::RgbaImage>, String> {
    let dir = crate::video_edit::work_dir().join(format!(
        "loop-{}-{}",
        std::process::id(),
        crate::video_edit::stamp()
    ));
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let mut args: Vec<String> = vec!["-y".into(), "-t".into(), seconds(max_ms), "-i".into()];
    args.push(source.to_string_lossy().into_owned());
    args.push("-vf".into());
    args.push(format!(
        "fps={fps},scale={edge}:{edge}:force_original_aspect_ratio=decrease"
    ));
    args.push(dir.join("f-%04d.png").to_string_lossy().into_owned());
    let ran = crate::video_edit::run_ffmpeg(&args);
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    names.sort();
    let frames: Vec<image::RgbaImage> = names
        .iter()
        .filter_map(|path| image::open(path).ok().map(|image| image.to_rgba8()))
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    ran?;
    if frames.is_empty() {
        return Err("no frames".into());
    }
    Ok(frames)
}

/// The clip may go out as it is: not turned, moved or drawn on, kept
/// whole, at most a minute, an MP4 already in story shape (tdesktop posts
/// an untouched fitting video as is).
pub fn posts_as_is(job: &StoryVideoJob, fitted: Rect) -> bool {
    let Some(clip) = &job.background else {
        return false;
    };
    let mp4 = clip
        .source
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"));
    let aspect = f64::from(clip.info.width) / f64::from(clip.info.height.max(1));
    let story_shaped = (aspect - CANVAS_WIDTH / CANVAS_HEIGHT).abs() < 0.01;
    mp4 && story_shaped
        && job.layers.is_empty()
        && clip.turns == 0
        && !clip.flipped
        && clip.rect == fitted
        && clip.trim.from_ms == 0
        && clip.trim.till_ms >= clip.info.duration_ms
        && clip.info.duration_ms <= MAX_LENGTH_MS
        && (clip.trim.volume - 1.0).abs() < f64::EPSILON
}

#[cfg(test)]
#[path = "story_video_tests.rs"]
mod tests;
