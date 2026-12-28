//! The picture a video is sent with, from the shipped decoder alone (no
//! `ffmpeg` or `ffprobe` program). Skipped where the decoder library is not
//! built (`scripts/build-ffmpeg.sh`).
use super::*;
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// `decode_frame` into a scratch file, with the JPEG read back.
fn decoded(name: &str) -> Option<(i32, i32, image::RgbImage)> {
    if !crate::video_decode::available() {
        return None;
    }
    let dir = crate::scratch::temp_work_dir(&format!("quill-thumbnail-{name}"));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let dest = dir.join(format!("{name}.jpg"));
    let (width, height) = decode_frame(&fixture(name), 0, THUMBNAIL_SIDE, &dest).expect("a frame");
    let picture = image::open(&dest).expect("a JPEG").to_rgb8();
    assert!(std::fs::metadata(&dest).expect("written").len() < 200 * 1024);
    let _ = std::fs::remove_dir_all(dir);
    Some((width, height, picture))
}

#[test]
fn the_decoder_makes_a_jpeg_within_telegrams_box_without_ffmpeg() {
    for name in ["clip-h264-aac.mp4", "clip-vp9.webm"] {
        let Some((width, height, picture)) = decoded(name) else {
            return;
        };
        assert!((1..=320).contains(&width) && (1..=320).contains(&height));
        assert_eq!(picture.dimensions(), (width as u32, height as u32));
    }
}

#[test]
fn a_rotated_clip_gets_an_upright_picture() {
    let Some((width, height, _)) = decoded("clip-rotated.mp4") else {
        return;
    };
    assert!(height > width, "{width}x{height}");
}

#[test]
fn the_decoder_probes_a_video_without_ffprobe() {
    if !crate::video_decode::available() {
        return;
    }
    let probe =
        super::super::probe_with_decoder(&fixture("clip-vp9.webm"), false).expect("a probe");
    assert!(probe.width > 0 && probe.height > 0);
}

#[test]
fn a_file_that_is_no_video_gets_no_picture() {
    let dir = crate::scratch::temp_work_dir("quill-thumbnail-junk");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let junk = dir.join("junk.mp4");
    std::fs::write(&junk, b"not a media file").expect("write");
    assert_eq!(write_video_thumbnail(&junk, 0), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_read_that_misses_its_deadline_is_dropped_and_its_result_discarded() {
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    let (discarded, late) = std::sync::mpsc::channel();
    let answer = within(
        Duration::ZERO,
        move || blocked.recv().is_ok(),
        move |result| {
            let _ = discarded.send(result);
        },
    );
    assert_eq!(answer, None);
    // The read ends after all: its result goes to `discard`, not to anyone.
    release.send(()).expect("the reader waits");
    assert_eq!(late.recv(), Ok(true));
}

/// A named pipe nobody writes to reads like a stalled disk: without the
/// deadline, opening it never returns.
#[cfg(unix)]
#[test]
fn a_video_that_cannot_be_read_goes_without_a_picture() {
    let dir = crate::scratch::temp_work_dir("quill-thumbnail-stalled");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let pipe = dir.join("stalled.mp4");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .is_ok_and(|status| status.success());
    if !made {
        return;
    }
    assert_eq!(write_video_thumbnail_within(&pipe, 0, Duration::ZERO), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// The reading thread is a guarded one: a decoder panic there is a caught
/// panic (no "closed unexpectedly" next launch), and the caller has its
/// answer at once instead of at the deadline.
#[test]
fn a_panic_while_reading_media_is_contained() {
    let never = Duration::from_secs(3600);
    let caught = within(never, crate::thread_guard::panic_will_be_caught, |_| {});
    assert_eq!(caught, Some(true));
    let answer: Option<()> = within(never, || panic!("decoder"), |()| {});
    assert_eq!(answer, None);
}
