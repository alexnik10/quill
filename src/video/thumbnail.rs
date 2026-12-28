//! The picture Quill sends with a video, a GIF or a round video
//! (`inputThumbnail`), as tdesktop's `FileLoadTask` does for every video.
//!
//! TDLib uploads only the thumbnail the app gives it: without one the message
//! has no picture while it uploads, and none after unless the server makes
//! one. The frame comes from the decoder Quill already ships
//! (`video_decode`), so nothing has to be installed; `ffmpeg` is tried only
//! where that decoder is missing (a source build). Blocks: run it off the
//! interface thread.
#![deny(clippy::indexing_slicing)]

use super::VideoNoteThumbnail;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Telegram's box for a video's thumbnail (schema: "usually shouldn't exceed
/// 320").
pub const THUMBNAIL_SIDE: u32 = 320;

/// The side of a round video's thumbnail.
const NOTE_SIDE: u32 = 240;

/// How long one picture may take: past it the video goes without one. The
/// decoder has no time limit of its own, and a stalled disk or a seek far
/// into a large file would hold every send behind it.
pub const THUMBNAIL_LIMIT: Duration = Duration::from_secs(10);

/// Run `work` on its own thread and wait at most `limit` for it. A result
/// that comes later goes to `discard`, never to the caller. A thread stuck in
/// the file system is left behind.
pub(crate) fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
    discard: impl FnOnce(T) + Send + 'static,
) -> Option<T> {
    // A rendezvous: the send fails once nobody waits, whenever that is.
    let (done, answer) = std::sync::mpsc::sync_channel(0);
    // Guarded: a decoder panic ends this thread alone, and dropping `done`
    // answers the caller at once.
    crate::thread_guard::spawn_guarded("quill-media-read", move || {
        if let Err(late) = done.send(work()) {
            discard(late.0);
        }
    })
    .ok()?;
    answer.recv_timeout(limit).ok()
}

/// A JPEG of the frame at `at_secs` (the video's cover time), at most
/// [`THUMBNAIL_SIDE`] a side. `None` when the file cannot be decoded, or not
/// within [`THUMBNAIL_LIMIT`].
pub fn write_video_thumbnail(src: &Path, at_secs: i32) -> Option<VideoNoteThumbnail> {
    write_video_thumbnail_within(src, at_secs, THUMBNAIL_LIMIT)
}

fn write_video_thumbnail_within(
    src: &Path,
    at_secs: i32,
    limit: Duration,
) -> Option<VideoNoteThumbnail> {
    let src = src.to_path_buf();
    write(limit, move |dest| {
        decode_frame(&src, at_secs, THUMBNAIL_SIDE, dest).or_else(|| {
            let _ = std::fs::remove_file(dest);
            ffmpeg_frame(&src, at_secs, THUMBNAIL_SIDE, dest)
        })
    })
}

/// The first frame of a round video, 240 square as it has always gone out
/// (`ffmpeg` scales a smaller clip up; the decoder, for a machine without
/// it, does not).
pub fn write_video_note_thumbnail(src: &Path) -> Option<VideoNoteThumbnail> {
    let side = NOTE_SIDE as i32;
    let src = src.to_path_buf();
    write(THUMBNAIL_LIMIT, move |dest| {
        ffmpeg_frame(&src, 0, NOTE_SIDE, dest)
            .map(|_| (side, side))
            .or_else(|| {
                let _ = std::fs::remove_file(dest);
                decode_frame(&src, 0, NOTE_SIDE, dest)
            })
    })
}

/// Run `make` on a fresh file in the thumbnail folder; it answers with the
/// picture's size.
fn write(
    limit: Duration,
    make: impl FnOnce(&Path) -> Option<(i32, i32)> + Send + 'static,
) -> Option<VideoNoteThumbnail> {
    // Same shared `{temp}/quill-media-cache` tree the viewer-cache sweep
    // test deletes. Hold the lock for the whole write so a parallel sweep
    // cannot remove the directory mid-write or recreate it under the
    // sweep test's absence check.
    #[cfg(test)]
    let _guard = crate::local_path::lock_shared_media_cache();
    let dir = crate::local_path::media_cache_base().join("video-note-thumbs");
    crate::local_path::secure_create_dir(&dir).ok()?;
    let dest: PathBuf = dir.join(format!("{}.jpg", crate::scratch::unique_stamp()));
    let (out, late) = (dest.clone(), dest.clone());
    let made = within(
        limit,
        move || make(&out),
        move |_| {
            let _ = std::fs::remove_file(late);
        },
    );
    let Some((width, height)) = made.flatten() else {
        let _ = std::fs::remove_file(&dest);
        return None;
    };
    // Owner-only thumbnail (defense in depth; the 0700 parent is the barrier).
    let _ = crate::local_path::restrict_file(&dest);
    Some(VideoNoteThumbnail {
        path: dest,
        width,
        height,
    })
}

/// The frame through the shipped decoder, saved as a JPEG.
#[cfg(feature = "ui")]
fn decode_frame(src: &Path, at_secs: i32, side: u32, dest: &Path) -> Option<(i32, i32)> {
    use crate::video_decode::{Pixels, ThumbnailDecoder, available};
    if !available() {
        return None;
    }
    let mut decoder = ThumbnailDecoder::open(src, side, side).ok()?;
    // A cover time past the end falls back to the start.
    let frame = decoder
        .frame_at(f64::from(at_secs.max(0)), false)
        .or_else(|_| decoder.frame_at(0.0, false))
        .ok()?;
    let Pixels::Bgra(bgra) = &frame.pixels else {
        return None;
    };
    let rgb: Vec<u8> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, _]| [r, g, b])
        .collect();
    let file = std::fs::File::create(dest).ok()?;
    let mut writer = std::io::BufWriter::new(file);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 80)
        .encode(
            &rgb,
            frame.width,
            frame.height,
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    std::io::Write::flush(&mut writer).ok()?;
    Some((
        i32::try_from(frame.width).ok()?,
        i32::try_from(frame.height).ok()?,
    ))
}

#[cfg(not(feature = "ui"))]
fn decode_frame(_: &Path, _: i32, _: u32, _: &Path) -> Option<(i32, i32)> {
    None
}

/// The same frame with the `ffmpeg` program. It does not say what size it
/// wrote, so the size is left 0 ("unknown" in the schema).
fn ffmpeg_frame(src: &Path, at_secs: i32, side: u32, dest: &Path) -> Option<(i32, i32)> {
    let mut command = crate::media_tools::command("ffmpeg");
    command.args(["-y", "-hide_banner", "-loglevel", "error"]);
    if at_secs > 0 {
        command.args(["-ss", &at_secs.to_string()]);
    }
    command
        .arg("-i")
        .arg(src)
        .args(["-frames:v", "1", "-vf"])
        .arg(format!(
            "scale={side}:{side}:force_original_aspect_ratio=decrease"
        ))
        .args(["-q:v", "5"])
        .arg(dest)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let status =
        crate::child_timeout::status_within(&mut command, crate::child_timeout::PROBE_LIMIT * 3)
            .ok()?;
    (status.success() && dest.is_file()).then_some((0, 0))
}

#[cfg(test)]
#[cfg(feature = "ui")]
#[path = "thumbnail_tests.rs"]
mod tests;
