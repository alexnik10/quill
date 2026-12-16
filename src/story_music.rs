//! Music on a new story, as Telegram Desktop posts it
//! (`media_stories_post.cpp`, `Media::Encode`): the track is mixed into the
//! story's sound before it goes out, so every client hears it in the video,
//! and the track itself rides along as `postStory.music` for the viewer's
//! music disc. A photo story with music becomes a video of the photo as
//! long as the track (at most a minute); a video keeps its picture and gets
//! the track mixed under its own sound.
#![deny(clippy::indexing_slicing)]

use crate::story_composer::{StoryMedia, StoryMediaKind};
use crate::task_hold::TaskHold;
use crate::telegram::requests::{STORY_MUSIC_MAX_SECS, StoryMusicInput};
use std::path::{Path, PathBuf};

/// The music picked for a new story.
#[derive(Debug, Clone, PartialEq)]
pub struct StoryMusicPick {
    pub path: PathBuf,
    pub title: String,
    pub performer: String,
    /// The whole file's length; the story takes at most a minute of it.
    pub duration_secs: f64,
}

impl StoryMusicPick {
    /// The seconds of music the story carries.
    pub fn story_secs(&self) -> f64 {
        self.duration_secs
            .clamp(0.0, f64::from(STORY_MUSIC_MAX_SECS))
    }

    /// "Performer – Title", whichever half is there, or the file's name.
    pub fn name(&self) -> String {
        let file_name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        track_name(&self.title, &self.performer, &file_name)
    }
}

/// A track's name as tdesktop writes it (`FormatSongNameFor`):
/// "Performer – Title", whichever half is there, or the file's name.
pub fn track_name(title: &str, performer: &str, file_name: &str) -> String {
    let (title, performer) = (title.trim(), performer.trim());
    match (performer.is_empty(), title.is_empty()) {
        (false, false) => format!("{performer} \u{2013} {title}"),
        (true, false) => title.to_string(),
        (false, true) => performer.to_string(),
        (true, true) => file_name.to_string(),
    }
}

/// The composer's music slot.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum StoryMusicSlot {
    /// No music.
    #[default]
    Empty,
    /// The picked file is being read (its length and tags); the work ends
    /// with the slot.
    Reading { path: PathBuf, _probe: TaskHold },
    /// The music goes with the story.
    Picked(StoryMusicPick),
}

impl StoryMusicSlot {
    pub fn picked(&self) -> Option<&StoryMusicPick> {
        match self {
            Self::Picked(pick) => Some(pick),
            Self::Empty | Self::Reading { .. } => None,
        }
    }
}

/// A story ready to post with its music: the mixed video and the cut track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixedStory {
    pub media: StoryMedia,
    pub music: StoryMusicInput,
}

/// Read an audio file's length and tags with ffprobe. Blocks; call it off
/// the UI thread.
pub fn probe_story_music(path: &Path) -> Result<StoryMusicPick, String> {
    let mut command = crate::media_tools::command("ffprobe");
    command
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type:format=duration:format_tags=title,artist,album_artist",
            "-of",
            "json",
        ])
        .arg(path);
    let output =
        crate::child_timeout::output_within(&mut command, crate::child_timeout::PROBE_LIMIT)
            .map_err(|_| could_not_read())?;
    if !output.status.success() {
        return Err(could_not_read());
    }
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|_| could_not_read())?;
    parse_probe(path, &value).ok_or_else(could_not_read)
}

fn could_not_read() -> String {
    crate::lang::tr(crate::lang::keys::Q_STORY_MUSIC_COULD_NOT_READ).to_string()
}

/// The pick from ffprobe's JSON: a file with a sound stream and a length.
fn parse_probe(path: &Path, value: &serde_json::Value) -> Option<StoryMusicPick> {
    let has_audio = value
        .get("streams")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|streams| {
            streams
                .iter()
                .any(|stream| stream.get("codec_type").and_then(|t| t.as_str()) == Some("audio"))
        });
    let format = value.get("format")?;
    let duration_secs = format
        .get("duration")
        .and_then(serde_json::Value::as_str)
        .and_then(|secs| secs.parse::<f64>().ok())
        .filter(|secs| secs.is_finite() && *secs > 0.0)?;
    if !has_audio {
        return None;
    }
    let tag = |names: &[&str]| {
        let tags = format.get("tags")?;
        names.iter().find_map(|name| {
            tags.as_object()?
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .and_then(|(_, value)| value.as_str())
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        })
    };
    let title = tag(&["title"]).unwrap_or_else(|| {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    Some(StoryMusicPick {
        path: path.to_path_buf(),
        title,
        performer: tag(&["artist", "album_artist"]).unwrap_or_default(),
        duration_secs,
    })
}

/// The story's frame size (tdesktop `Media::Stories` posts 720x1280).
const FRAME: (u32, u32) = (720, 1280);

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_string()).collect()
}

fn secs(value: f64) -> String {
    format!("{value:.3}")
}

/// ffmpeg arguments that cut the track to the story's length as AAC, for
/// `postStory.music`.
pub fn track_args(music: &StoryMusicPick, length: f64, output: &Path) -> Vec<String> {
    let mut args = strings(&["-y", "-v", "error", "-i"]);
    args.push(music.path.to_string_lossy().into_owned());
    args.extend(strings(&["-t"]));
    args.push(secs(length));
    args.extend(strings(&["-vn", "-c:a", "aac", "-b:a", "128k"]));
    args.push(output.to_string_lossy().into_owned());
    args
}

/// ffmpeg arguments that turn a photo into a story video as long as the
/// music, with the music as its sound: the photo fitted inside the frame
/// over a blurred, filled copy of itself.
pub fn photo_args(photo: &str, music: &StoryMusicPick, output: &Path) -> Vec<String> {
    let (w, h) = FRAME;
    let filter = format!(
        "[0:v]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur=24:2[bg];\
         [0:v]scale={w}:{h}:force_original_aspect_ratio=decrease[fg];\
         [bg][fg]overlay=(W-w)/2:(H-h)/2,fps=30,format=yuv420p[v]"
    );
    let mut args = strings(&["-y", "-v", "error", "-loop", "1", "-i", photo, "-i"]);
    args.push(music.path.to_string_lossy().into_owned());
    args.push("-t".into());
    args.push(secs(music.story_secs()));
    args.extend(strings(&[
        "-filter_complex",
        &filter,
        "-map",
        "[v]",
        "-map",
        "1:a",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "23",
        "-tune",
        "stillimage",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-movflags",
        "+faststart",
    ]));
    args.push(output.to_string_lossy().into_owned());
    args
}

/// ffmpeg arguments that put the music under a video's own sound (or in
/// place of none), keeping the picture as it is and the video's length.
pub fn video_args(
    video: &str,
    has_audio: bool,
    music: &StoryMusicPick,
    output: &Path,
) -> Vec<String> {
    let mut args = strings(&["-y", "-v", "error", "-i", video, "-t"]);
    args.push(secs(music.story_secs()));
    args.push("-i".into());
    args.push(music.path.to_string_lossy().into_owned());
    if has_audio {
        args.extend(strings(&[
            "-filter_complex",
            "[0:a][1:a]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[a]",
            "-map",
            "0:v:0",
            "-map",
            "[a]",
        ]));
    } else {
        args.extend(strings(&["-map", "0:v:0", "-map", "1:a:0", "-shortest"]));
    }
    args.extend(strings(&[
        "-c:v",
        "copy",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-movflags",
        "+faststart",
    ]));
    args.push(output.to_string_lossy().into_owned());
    args
}

fn run(program: std::process::Command, args: &[String], media_secs: f64) -> Result<(), String> {
    let mut command = program;
    command.args(args);
    let failed = || crate::lang::tr(crate::lang::keys::Q_STORY_MUSIC_COULD_NOT_MIX).to_string();
    match crate::child_timeout::output_within(
        &mut command,
        crate::child_timeout::transcode_limit(media_secs),
    ) {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            eprintln!(
                "quill: story music ffmpeg failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            Err(failed())
        }
        Err(_) => Err(failed()),
    }
}

/// Mix `music` into the story's media and cut the track, into `dir`.
/// Blocks for as long as ffmpeg runs; call it off the UI thread.
pub fn mix_story_music(
    media: &StoryMedia,
    music: &StoryMusicPick,
    dir: &Path,
) -> Result<MixedStory, String> {
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let track = dir.join("music.m4a");
    let video = dir.join("story.mp4");
    // A video story keeps its own length, and the track is cut to it.
    let video_source = match media.kind {
        StoryMediaKind::Video => crate::video_edit::probe_source(Path::new(&media.path)),
        StoryMediaKind::Photo | StoryMediaKind::Unknown => None,
    };
    let secs = match &video_source {
        Some(source) if source.duration_ms > 0 => {
            music.story_secs().min(source.duration_ms as f64 / 1000.0)
        }
        _ => music.story_secs(),
    };
    run(
        crate::media_tools::quiet_command("ffmpeg"),
        &track_args(music, secs, &track),
        secs,
    )?;
    match media.kind {
        StoryMediaKind::Photo => {
            let (w, h) = FRAME;
            let job = crate::video_encoder::h264_job(
                "Story music",
                &photo_args(&media.path, music, &video),
                w.saturating_mul(h),
            )?;
            run(
                crate::video_encoder::quiet_command_for(&job.program),
                &job.args,
                secs,
            )?;
        }
        StoryMediaKind::Video => {
            let has_audio = video_source.is_some_and(|source| source.has_audio);
            run(
                crate::media_tools::quiet_command("ffmpeg"),
                &video_args(&media.path, has_audio, music, &video),
                secs,
            )?;
        }
        StoryMediaKind::Unknown => {
            return Err(
                crate::lang::tr(crate::lang::keys::Q_STORY_MUSIC_COULD_NOT_MIX).to_string(),
            );
        }
    }
    let utf8 = |path: &Path| path.to_str().map(str::to_string);
    let (Some(video), Some(track)) = (utf8(&video), utf8(&track)) else {
        return Err(crate::lang::tr(crate::lang::keys::Q_STORY_MUSIC_COULD_NOT_MIX).to_string());
    };
    Ok(MixedStory {
        media: StoryMedia {
            path: video,
            kind: StoryMediaKind::Video,
            areas: media.areas.clone(),
        },
        music: StoryMusicInput {
            path: track,
            duration: (secs.ceil() as i32).max(1),
            title: music.title.clone(),
            performer: music.performer.clone(),
        },
    })
}

/// A fresh folder for one post's mixed files.
pub fn mix_dir() -> PathBuf {
    let stamp = crate::clock::SystemTime::now()
        .duration_since(crate::clock::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    crate::scratch::temp_work_dir("quill-story-music").join(stamp.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pick(secs: f64) -> StoryMusicPick {
        StoryMusicPick {
            path: PathBuf::from("/m/song.mp3"),
            title: "Song".into(),
            performer: "Band".into(),
            duration_secs: secs,
        }
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let at = args.iter().position(|arg| arg == flag)?;
        args.get(at + 1).map(String::as_str)
    }

    #[test]
    fn probe_reads_tags_and_length_and_falls_back_to_the_file_name() {
        let path = Path::new("/m/night-drive.mp3");
        let tagged = json!({
            "streams": [{"codec_type": "audio"}],
            "format": {"duration": "214.5", "tags": {"TITLE": "Night Drive", "artist": "Owls"}}
        });
        let pick = parse_probe(path, &tagged).expect("pick");
        assert_eq!(pick.title, "Night Drive");
        assert_eq!(pick.performer, "Owls");
        assert_eq!(pick.duration_secs, 214.5);
        assert_eq!(pick.name(), "Owls \u{2013} Night Drive");

        let bare = json!({"streams": [{"codec_type": "audio"}], "format": {"duration": "9"}});
        let pick = parse_probe(path, &bare).expect("pick");
        assert_eq!(pick.title, "night-drive");
        assert_eq!(pick.performer, "");

        let silent = json!({"streams": [{"codec_type": "video"}], "format": {"duration": "9"}});
        assert!(parse_probe(path, &silent).is_none());
    }

    #[test]
    fn a_track_is_named_by_performer_and_title_or_falls_back() {
        assert_eq!(track_name("Song", "Band", "s.mp3"), "Band \u{2013} Song");
        assert_eq!(track_name("Song", "", "s.mp3"), "Song");
        assert_eq!(track_name("", "Band", "s.mp3"), "Band");
        assert_eq!(track_name(" ", "", "s.mp3"), "s.mp3");
    }

    #[test]
    fn a_story_takes_at_most_a_minute_of_music() {
        assert_eq!(pick(214.0).story_secs(), 60.0);
        assert_eq!(pick(12.5).story_secs(), 12.5);
        let args = track_args(&pick(214.0), 60.0, Path::new("/o/music.m4a"));
        assert_eq!(after(&args, "-t"), Some("60.000"));
        assert_eq!(args.last().map(String::as_str), Some("/o/music.m4a"));
    }

    #[test]
    fn a_photo_becomes_a_video_as_long_as_the_music() {
        let args = photo_args("/p/photo.jpg", &pick(30.0), Path::new("/o/story.mp4"));
        assert_eq!(after(&args, "-loop"), Some("1"));
        assert_eq!(after(&args, "-t"), Some("30.000"));
        assert_eq!(after(&args, "-c:v"), Some("libx264"));
        assert!(after(&args, "-filter_complex").is_some_and(|f| f.contains("720:1280")));
    }

    #[test]
    fn a_video_keeps_its_picture_and_mixes_its_sound_with_the_music() {
        let out = Path::new("/o/story.mp4");
        let mixed = video_args("/v/clip.mp4", true, &pick(90.0), out);
        assert_eq!(after(&mixed, "-c:v"), Some("copy"));
        assert!(after(&mixed, "-filter_complex").is_some_and(|f| f.contains("amix")));
        let silent = video_args("/v/clip.mp4", false, &pick(90.0), out);
        assert!(after(&silent, "-filter_complex").is_none());
        assert!(silent.iter().any(|arg| arg == "-shortest"));
    }
}
