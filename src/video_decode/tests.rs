use super::decode_loop::{Step, next_step};
use super::{
    AUDIO_HIGH_SECS, AUDIO_LOW_SECS, AUDIO_OUTPUT_LATENCY, AudioChunk, BGRA_KEPT, BgraPool, Clock,
    Demuxer, Item, MediaInfo, OpenOptions, PixelOutput, Pixels, Player, VideoFrame, YuvColor, lock,
    rotate_bgra, take_due,
};
use crate::clock::Instant;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

// Quill.app plays with AVPlayer, so the macOS FFmpeg has no dav1d.
#[cfg(not(target_os = "macos"))]
mod av1;
mod decode_panic;
mod hardware;
mod nv12;
mod stream_shapes;

/// How far a test moves the player's clock at a time: under a 25 fps
/// picture's 40 ms, so none is skipped.
const STEP: Duration = Duration::from_millis(10);

fn frame(pts: f64) -> VideoFrame {
    VideoFrame::bgra(pts, 1, 1, vec![0; 4])
}

#[test]
fn rotate_turns_pictures_clockwise_and_packs_rows() {
    // 2x1 picture, stride 12 (4 bytes of row padding): A B.
    let a = [1, 1, 1, 255];
    let b = [2, 2, 2, 255];
    let mut src = Vec::new();
    src.extend(a);
    src.extend(b);
    src.extend([9; 4]);
    let (same, w, h) = rotate_bgra(&src, 2, 1, 12, 0, &BgraPool::default());
    assert_eq!((w, h), (2, 1));
    assert_eq!(same, [a, b].concat());
    // 90° clockwise: A on top, B below.
    let (cw, w, h) = rotate_bgra(&src, 2, 1, 12, 90, &BgraPool::default());
    assert_eq!((w, h), (1, 2));
    assert_eq!(cw, [a, b].concat());
    let (half, w, h) = rotate_bgra(&src, 2, 1, 12, 180, &BgraPool::default());
    assert_eq!((w, h), (2, 1));
    assert_eq!(half, [b, a].concat());
    let (ccw, w, h) = rotate_bgra(&src, 2, 1, 12, 270, &BgraPool::default());
    assert_eq!((w, h), (1, 2));
    assert_eq!(ccw, [b, a].concat());
}

/// A picture shorter than `stride * height` used to index past the
/// buffer; now it comes back empty.
#[test]
fn rotate_rejects_a_buffer_shorter_than_its_rows() {
    let src = [0u8; 12];
    for rotation in [0, 90, 180, 270] {
        assert_eq!(
            rotate_bgra(&src, 2, 2, 8, rotation, &BgraPool::default()),
            (Vec::new(), 0, 0)
        );
        assert_eq!(
            rotate_bgra(&src, 4, 1, 8, rotation, &BgraPool::default()),
            (Vec::new(), 0, 0)
        );
        assert_eq!(
            rotate_bgra(&src, 2, 0, 8, rotation, &BgraPool::default()),
            (Vec::new(), 0, 0)
        );
    }
    // A tight last row is enough.
    let (out, w, h) = rotate_bgra(&src, 1, 2, 8, 0, &BgraPool::default());
    assert_eq!((out.len(), w, h), (8, 1, 2));
}

#[test]
fn rotate_90_maps_the_left_column_to_the_top_row() {
    // 2x2: [A B / C D] turned clockwise is [C A / D B].
    let px = |v: u8| [v, v, v, 255];
    let src = [px(1), px(2), px(3), px(4)].concat();
    let (out, w, h) = rotate_bgra(&src, 2, 2, 8, 90, &BgraPool::default());
    assert_eq!((w, h), (2, 2));
    assert_eq!(out, [px(3), px(1), px(4), px(2)].concat());
}

/// A picture with no columns has nothing to turn (it used to split the
/// output into chunks of zero bytes).
#[test]
fn a_zero_width_picture_turns_to_nothing() {
    for rotation in [0, 90, 180, 270] {
        let (out, ..) = rotate_bgra(&[], 0, 4, 0, rotation, &BgraPool::default());
        assert!(out.is_empty(), "rotation {rotation}");
    }
}

/// A player's BGRA pictures are turned into the buffers its images hand
/// back, instead of a new one per picture.
#[test]
fn a_bgra_buffer_handed_back_is_turned_into_again() {
    let pool = BgraPool::default();
    let src = [7u8; 16];
    let (mut first, ..) = rotate_bgra(&src, 2, 2, 8, 90, &pool);
    assert_eq!(first.capacity(), 16, "a new buffer");
    // The spare byte tells the handed-back buffer from a new one.
    first.reserve_exact(1);
    pool.give(first);
    let (again, w, h) = rotate_bgra(&src, 2, 2, 8, 0, &pool);
    assert!(again.capacity() > 16);
    assert_eq!((again.as_slice(), w, h), (src.as_slice(), 2, 2));
    // After a size change the kept buffers go.
    pool.give(again);
    let (small, ..) = rotate_bgra(&src, 1, 2, 8, 0, &pool);
    assert_eq!(small.len(), 8);
    assert_eq!(pool.take(16).capacity(), 16);
}

/// A pool keeps a few idle buffers, and none once the clip shows NV12
/// pictures, until it decodes BGRA again.
#[test]
fn a_pool_lets_its_buffers_go_once_nv12_pictures_show() {
    // A clip with no pictures of its own: only the NV12 one below shows.
    let (mut player, _) = scripted_player(Some(0), false, 2);
    let pool = player.bgra_pool().clone();
    for _ in 0..8 {
        pool.give(vec![0; 16]);
    }
    assert_eq!(pool.held_bytes(), BGRA_KEPT * 16);
    lock(&player.shared.state).video.push_front(VideoFrame {
        pixels: Pixels::Nv12 {
            bytes: Arc::from(vec![16u8; 6]),
            color: YuvColor::default(),
        },
        ..VideoFrame::bgra(0.0, 2, 2, Vec::new())
    });
    player.play();
    assert!(player.take_frame().is_some());
    assert_eq!(pool.held_bytes(), 0);
    // An image of an earlier BGRA picture leaves the screen.
    pool.give(vec![0; 16]);
    assert_eq!(pool.held_bytes(), 0);
    drop(pool.take(16));
    pool.give(vec![0; 16]);
    assert_eq!(pool.held_bytes(), 16);
}

#[test]
fn clock_holds_after_a_seek_until_released() {
    let t0 = Instant::now();
    let mut clock = Clock::new();
    clock.play(t0);
    clock.seek(2.0, t0);
    assert_eq!(clock.position(t0 + Duration::from_secs(1)), 2.0);
    let t1 = t0 + Duration::from_secs(1);
    clock.release(t1);
    let p = clock.position(t1 + Duration::from_millis(500));
    assert!((p - 2.5).abs() < 1e-9, "{p}");
}

#[test]
fn clock_pauses_and_scales_with_rate() {
    let t0 = Instant::now();
    let mut clock = Clock::new();
    clock.release(t0);
    clock.play(t0);
    let t1 = t0 + Duration::from_secs(1);
    clock.set_rate(2.0, t1);
    let t2 = t1 + Duration::from_secs(1);
    assert!((clock.position(t2) - 3.0).abs() < 1e-9);
    clock.pause(t2);
    assert!((clock.position(t2 + Duration::from_secs(5)) - 3.0).abs() < 1e-9);
    // A nonsense rate falls back to normal speed.
    clock.set_rate(f64::NAN, t2);
    clock.play(t2);
    assert!((clock.position(t2 + Duration::from_secs(1)) - 4.0).abs() < 1e-9);
}

#[test]
fn take_due_shows_the_newest_due_picture_and_drops_late_ones() {
    let mut queue: VecDeque<VideoFrame> = [0.0, 0.04, 0.08, 0.12].map(frame).into();
    // Nothing due yet before the first picture's time…
    let mut early: VecDeque<VideoFrame> = [0.5].map(frame).into();
    assert!(take_due(&mut early, 0.0, false).is_none());
    // …unless it is the first picture after a seek.
    assert_eq!(take_due(&mut early, 0.0, true).map(|f| f.pts), Some(0.5));
    // At 0.09 the 0.08 picture is due; 0.0 and 0.04 are late and dropped.
    assert_eq!(take_due(&mut queue, 0.09, false).map(|f| f.pts), Some(0.08));
    assert_eq!(queue.len(), 1);
    // Half a refresh early still counts as due.
    assert_eq!(
        take_due(&mut queue, 0.115, false).map(|f| f.pts),
        Some(0.12)
    );
}

#[test]
fn decoding_stops_at_the_queue_bounds() {
    assert_eq!(next_step(Some((1, 3)), None), Step::Decode);
    assert_eq!(next_step(Some((3, 3)), None), Step::Wait);
    assert_eq!(
        next_step(Some((3, 3)), Some(AUDIO_LOW_SECS / 2.0)),
        Step::ReachForSound
    );
    assert_eq!(next_step(Some((3, 3)), Some(AUDIO_LOW_SECS)), Step::Wait);
    assert_eq!(next_step(Some((0, 3)), Some(AUDIO_HIGH_SECS)), Step::Wait);
    assert_eq!(next_step(None, Some(0.0)), Step::Decode);
    assert_eq!(next_step(None, Some(AUDIO_LOW_SECS)), Step::Wait);
}

#[test]
fn open_options_budget_picture_memory() {
    let inline = OpenOptions::inline(640);
    assert!(!inline.want_audio);
    assert_eq!(inline.video_budget_bytes(), 640 * 640 * 4 * 3);
    let viewer = OpenOptions::viewer();
    assert!(viewer.want_audio);
    // Four 1920x1920 BGRA pictures at most: under 60 MB.
    assert!(viewer.video_budget_bytes() < 60 * 1024 * 1024);
}

/// A clip that never ends unless `frames` is set: pictures at `fps`, sound
/// in 20 ms chunks, in presentation order like a real interleaved file.
struct Scripted {
    fps: f64,
    frames: Option<usize>,
    audio: bool,
    next_video: f64,
    next_audio: f64,
    calls: Arc<AtomicUsize>,
}

const RATE: u32 = 1000;

impl Scripted {
    fn new(fps: f64, frames: Option<usize>, audio: bool, calls: Arc<AtomicUsize>) -> Self {
        Self {
            fps,
            frames,
            audio,
            next_video: 0.0,
            next_audio: 0.0,
            calls,
        }
    }

    fn end(&self) -> Option<f64> {
        self.frames.map(|n| n as f64 / self.fps)
    }
}

impl Demuxer for Scripted {
    fn info(&self) -> MediaInfo {
        MediaInfo {
            duration: self.end(),
            frame_rate: self.fps,
            width: 1,
            height: 1,
            has_video: true,
            has_audio: self.audio,
            sample_rate: RATE,
            channels: 1,
            ..MediaInfo::default()
        }
    }

    fn next(&mut self) -> Result<Option<Item>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let end = self.end().unwrap_or(f64::MAX);
        let video_left = self.next_video < end - 1e-9;
        let audio_left = self.audio && self.next_audio < end - 1e-9;
        if audio_left && (!video_left || self.next_audio <= self.next_video) {
            let pts = self.next_audio;
            self.next_audio += 0.02;
            return Ok(Some(Item::Audio(AudioChunk {
                pts,
                samples: vec![0.25; (RATE as f64 * 0.02) as usize],
            })));
        }
        if video_left {
            let pts = self.next_video;
            self.next_video += 1.0 / self.fps;
            return Ok(Some(Item::Video(frame(pts))));
        }
        Ok(None)
    }

    fn next_sound(&mut self) -> Result<Option<AudioChunk>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.audio || self.next_audio >= self.end().unwrap_or(f64::MAX) - 1e-9 {
            return Ok(None);
        }
        let pts = self.next_audio;
        self.next_audio += 0.02;
        Ok(Some(AudioChunk {
            pts,
            samples: vec![0.25; (RATE as f64 * 0.02) as usize],
        }))
    }

    fn seek(&mut self, secs: f64) -> Result<(), String> {
        // Restart at the picture covering `secs`.
        let index = (secs * self.fps).floor();
        self.next_video = index / self.fps;
        self.next_audio = secs;
        Ok(())
    }
}

fn scripted_player(frames: Option<usize>, audio: bool, queue: usize) -> (Player, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let demuxer = Scripted::new(25.0, frames, audio, calls.clone());
    let options = OpenOptions {
        max_width: 0,
        max_height: 0,
        threads: 1,
        want_audio: audio,
        video_frames: queue,
        output: PixelOutput::Bgra,
        hardware: false,
    };
    (
        Player::with_demuxer(Box::new(demuxer), options).expect("spawn the decode thread"),
        calls,
    )
}

#[test]
fn the_first_picture_shows_at_once_then_follows_the_clock() {
    let (mut player, calls) = scripted_player(None, false, 3);
    let progress = player.progress();
    progress.wait_until(|| player.info().is_some());
    let mut first = None;
    progress.wait_until(|| {
        first = player.take_frame();
        first.is_some()
    });
    assert_eq!(first.map(|f| f.pts), Some(0.0));
    // Paused: the clock doesn't run, no newer picture is due, though the
    // queue behind the first one is full.
    progress.wait_until(|| calls.load(Ordering::SeqCst) >= 3);
    assert!(player.take_frame().is_none());
    player.play();
    let mut shown = None;
    progress.play_until(STEP, || {
        if let Some(frame) = player.take_frame() {
            shown = Some(frame.pts);
        }
        shown.is_some_and(|pts| pts >= 0.08)
    });
    let position = player.position();
    assert!(position >= 0.08 - 0.01, "{position}");
}

#[test]
fn a_seek_drops_stale_pictures_and_restarts_there() {
    let (mut player, _) = scripted_player(Some(250), false, 3);
    let progress = player.progress();
    progress.wait_until(|| player.take_frame().is_some());
    player.seek(4.0);
    let mut after = None;
    progress.wait_until(|| {
        after = player.take_frame();
        after.is_some()
    });
    let pts = after.map(|f| f.pts).unwrap_or_default();
    assert!(
        (4.0 - 0.04..=4.0).contains(&pts),
        "first picture after seek: {pts}"
    );
    assert!((player.position() - 4.0).abs() < 1e-9);
}

#[test]
fn a_clip_ends_and_play_starts_it_over() {
    let (mut player, _) = scripted_player(Some(5), false, 3);
    let progress = player.progress();
    player.play();
    progress.play_until(STEP, || {
        player.take_frame();
        !player.is_playing()
    });
    assert!(
        (player.position() - 0.2).abs() < 1e-9,
        "{}",
        player.position()
    );
    player.play();
    assert!(player.is_playing());
    let mut first = None;
    progress.wait_until(|| {
        first = player.take_frame();
        first.is_some()
    });
    assert_eq!(first.map(|f| f.pts), Some(0.0));
}

#[test]
fn sound_is_the_clock() {
    let (mut player, _) = scripted_player(None, true, 3);
    let progress = player.progress();
    let mut tap = None;
    progress.wait_until(|| {
        tap = player.take_audio_tap();
        tap.is_some()
    });
    let mut tap = tap.expect("tap");
    assert_eq!((tap.sample_rate(), tap.channels()), (RATE, 1));
    progress.wait_until(|| player.take_frame().is_some());
    player.play();
    // Pull exactly half a second of sound (the output would at 1x).
    progress.pull_sound(&mut tap, (RATE / 2) as usize);
    let position = player.position();
    let expected = 0.5 - AUDIO_OUTPUT_LATENCY;
    assert!(
        (position - expected).abs() <= super::SYNC_TOLERANCE + 0.002,
        "position {position} for half a second of sound"
    );
}

#[test]
fn a_seek_restarts_the_sound_at_the_target() {
    let (mut player, _) = scripted_player(Some(500), true, 3);
    let progress = player.progress();
    let mut tap = None;
    progress.wait_until(|| {
        tap = player.take_audio_tap();
        tap.is_some()
    });
    let mut tap = tap.expect("tap");
    player.play();
    for _ in 0..300 {
        tap.next_sample();
    }
    player.seek(10.0);
    // Until new sound plays, the clock reads the target.
    assert!((player.position() - 10.0).abs() < 1e-9);
    progress.pull_sound(&mut tap, 100);
    let position = player.position();
    assert!(
        (10.0..10.2).contains(&position),
        "position after seek: {position}"
    );
}

#[test]
fn dropping_the_sound_falls_back_to_a_wall_clock_without_stalling() {
    let (mut player, calls) = scripted_player(None, true, 3);
    let progress = player.progress();
    progress.wait_until(|| player.info().is_some());
    drop(player.take_audio_tap());
    assert!(!player.has_sound());
    player.play();
    let mut latest = 0.0;
    progress.play_until(STEP, || {
        if let Some(frame) = player.take_frame() {
            latest = frame.pts;
        }
        latest >= 0.2
    });
    // Pictures kept coming although nobody drains the sound.
    assert!(calls.load(Ordering::SeqCst) > 5);
}

#[test]
fn the_sound_buffer_is_bounded() {
    let (mut player, calls) = scripted_player(None, true, 1000);
    let progress = player.progress();
    let mut tap = None;
    progress.wait_until(|| {
        tap = player.take_audio_tap();
        tap.is_some()
    });
    // Nobody pulls: the sound queue fills up to its cap, and the pictures
    // between the chunks are bounded with it (`decoding_stops_at_the_queue_bounds`
    // is why the thread then stops).
    let shared = tap.as_ref().map(|tap| tap.shared.clone()).expect("tap");
    progress.wait_until(|| shared.buffered_secs() >= AUDIO_HIGH_SECS);
    let settled = calls.load(Ordering::SeqCst);
    // AUDIO_HIGH_SECS of 20 ms chunks plus the pictures between them.
    let chunks = (AUDIO_HIGH_SECS / 0.02) as usize;
    assert!(settled <= chunks * 3, "{settled} decode calls");
    drop(tap);
}

// ---- The real decoder (skipped where the quillvideo shim isn't installed;
// set QUILL_VIDEO_LIB to run these against a build of it). ----

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Whether the real decoder can run. Without it these tests skip, unless
/// `QUILL_REQUIRE_VIDEO_LIB=1` (the CI jobs that build the shim set it),
/// which turns the skip into a failure.
fn decoder() -> bool {
    if super::available() {
        return true;
    }
    let reason = super::unavailable_reason().unwrap_or("unknown");
    // A shim that is there but out of date would skip these on every run.
    assert!(
        !reason.contains(super::ffi::STALE_HINT),
        "quillvideo is out of date ({reason})"
    );
    assert!(
        !require_video_lib(std::env::var_os("QUILL_REQUIRE_VIDEO_LIB").as_deref()),
        "QUILL_REQUIRE_VIDEO_LIB=1 but quillvideo is not available ({reason})"
    );
    eprintln!("skipping: quillvideo not available ({reason})");
    false
}

fn require_video_lib(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

#[test]
fn only_quill_require_video_lib_1_requires_the_shim() {
    assert!(require_video_lib(Some("1".as_ref())));
    assert!(!require_video_lib(Some("0".as_ref())));
    assert!(!require_video_lib(Some("".as_ref())));
    assert!(!require_video_lib(None));
}

fn decode_all(path: &Path, options: &OpenOptions) -> (MediaInfo, Vec<VideoFrame>, usize) {
    let mut demuxer = super::ffi::FfiDemuxer::open(path, options).expect("open fixture");
    let info = demuxer.info();
    let mut frames = Vec::new();
    let mut samples = 0;
    while let Some(item) = demuxer.next().expect("decode fixture") {
        match item {
            Item::Video(frame) => frames.push(frame),
            Item::Audio(chunk) => samples += chunk.samples.len(),
        }
    }
    (info, frames, samples)
}

/// The real decoder fills one buffer again and again when each picture
/// is let go before the next, as a playing clip's images are.
#[test]
fn ffmpeg_turns_bgra_pictures_into_handed_back_buffers() {
    if !decoder() {
        return;
    }
    let pool = BgraPool::default();
    let mut demuxer =
        super::ffi::FfiDemuxer::open(&fixture("clip-h264-aac.mp4"), &OpenOptions::viewer())
            .expect("open fixture")
            .with_bgra_pool(pool.clone());
    let mut handed_back = Vec::new();
    while let Some(item) = demuxer.next().expect("decode fixture") {
        if let Item::Video(frame) = item {
            let Pixels::Bgra(mut bytes) = frame.pixels else {
                panic!("the viewer asks for BGRA");
            };
            assert_eq!(bytes.len(), 96 * 64 * 4);
            // A new buffer is exactly one picture long; one handed back
            // here carries the spare byte.
            handed_back.push(bytes.capacity() > bytes.len());
            bytes.reserve_exact(1);
            pool.give(bytes);
        }
    }
    assert_eq!(handed_back.len(), 10);
    assert_eq!(handed_back.first(), Some(&false));
    assert!(handed_back.iter().skip(1).all(|&reused| reused));
}

#[test]
fn ffmpeg_decodes_h264_with_aac() {
    if !decoder() {
        return;
    }
    let (info, frames, samples) = decode_all(&fixture("clip-h264-aac.mp4"), &OpenOptions::viewer());
    assert_eq!((info.width, info.height, info.rotation), (96, 64, 0));
    assert_eq!(info.video_codec, "h264");
    assert_eq!(info.audio_codec, "aac");
    assert!(info.has_audio && info.channels == 1 && info.sample_rate == 48_000);
    assert!(info.duration.is_some_and(|d| (0.9..1.2).contains(&d)));
    assert_eq!(frames.len(), 10);
    // Presentation order despite B-frames.
    assert!(frames.windows(2).all(|w| w[0].pts < w[1].pts));
    assert!(frames[0].pts.abs() < 1e-6);
    let bgra = frames[0].pixels.bgra().expect("BGRA by default");
    assert_eq!(bgra.len(), 96 * 64 * 4);
    // testsrc2 is colourful and opaque.
    assert!(bgra.chunks(4).all(|px| px[3] == 255));
    assert!(bgra.chunks(4).any(|px| px[0] != px[1] || px[1] != px[2]));
    // About a second of mono sound.
    assert!((40_000..=56_000).contains(&samples), "{samples} samples");
}

#[test]
fn ffmpeg_scales_into_the_box_and_skips_sound_when_muted() {
    if !decoder() {
        return;
    }
    let (info, frames, samples) =
        decode_all(&fixture("clip-h264-aac.mp4"), &OpenOptions::inline(48));
    assert_eq!((info.width, info.height), (48, 32));
    assert!(!info.has_audio);
    assert_eq!(samples, 0);
    assert_eq!((frames[0].width, frames[0].height), (48, 32));
}

#[test]
fn ffmpeg_turns_rotated_clips_upright() {
    if !decoder() {
        return;
    }
    let (info, frames, _) = decode_all(&fixture("clip-rotated.mp4"), &OpenOptions::viewer());
    assert_eq!(info.rotation, 270);
    assert_eq!((info.width, info.height), (64, 96));
    assert_eq!((frames[0].width, frames[0].height), (64, 96));
}

#[test]
fn ffmpeg_decodes_vp9_webm() {
    if !decoder() {
        return;
    }
    let (info, frames, _) = decode_all(&fixture("clip-vp9.webm"), &OpenOptions::viewer());
    assert_eq!(info.video_codec, "vp9");
    assert_eq!((info.width, info.height), (64, 48));
    assert_eq!(frames.len(), 10);
}

#[test]
fn ffmpeg_seeks_to_the_picture_covering_the_target() {
    if !decoder() {
        return;
    }
    let mut demuxer =
        super::ffi::FfiDemuxer::open(&fixture("clip-h264-aac.mp4"), &OpenOptions::inline(96))
            .expect("open");
    demuxer.seek(0.55).expect("seek");
    let first = loop {
        match demuxer.next().expect("decode") {
            Some(Item::Video(frame)) => break frame,
            Some(Item::Audio(_)) => continue,
            None => panic!("no picture after seek"),
        }
    };
    assert!((first.pts - 0.5).abs() < 1e-6, "{}", first.pts);
}

#[test]
fn ffmpeg_reports_unreadable_files() {
    if !decoder() {
        return;
    }
    let err = super::ffi::FfiDemuxer::open(&fixture("missing.mp4"), &OpenOptions::viewer())
        .err()
        .expect("missing file fails");
    assert!(!err.is_empty());
    let not_video = fixture("tone-440hz.opus.ogg");
    // An audio-only file opens (sound, no picture) only when sound is wanted.
    assert!(super::ffi::FfiDemuxer::open(&not_video, &OpenOptions::inline(64)).is_err());
}

#[test]
fn ffmpeg_player_plays_a_clip_to_the_end() {
    if !decoder() {
        return;
    }
    let mut player =
        Player::open(&fixture("clip-h264-aac.mp4"), OpenOptions::inline(96)).expect("open");
    let progress = player.progress();
    player.play();
    let mut shown = 0;
    progress.play_until(STEP, || {
        if player.take_frame().is_some() {
            shown += 1;
        }
        !player.is_playing()
    });
    assert!(player.error().is_none());
    // At 10 fps over ~1 s, looked at every 10 ms: every picture shows.
    assert_eq!(shown, 10);
    assert!(player.position() >= 0.99);
}

#[test]
fn pictures_pace_on_the_wall_clock_until_the_sound_drifts_away() {
    use super::{SYNC_TOLERANCE, synced_position};
    // No sound: the wall clock.
    assert_eq!(synced_position(1.0, None), 1.0);
    // Small drift (the sound is pulled in bursts): stay smooth.
    assert_eq!(synced_position(1.0, Some(1.0 + SYNC_TOLERANCE * 0.9)), 1.0);
    assert_eq!(synced_position(1.0, Some(1.0 - SYNC_TOLERANCE * 0.9)), 1.0);
    // The sound stalled (decoder behind) or ran ahead: follow it.
    assert_eq!(synced_position(1.0, Some(0.9)), 0.9);
    assert_eq!(synced_position(1.0, Some(1.2)), 1.2);
}

#[test]
fn a_picture_is_taken_for_the_moment_it_reaches_the_screen() {
    let (mut player, _) = scripted_player(None, false, 4);
    let progress = player.progress();
    progress.wait_until(|| player.take_frame().is_some());
    player.play();
    // The queue fills to 0.04, 0.08 and 0.12. Asked for a frame that shows
    // 100 ms from now, the picture due then comes, not the one due now.
    progress.wait_until(|| lock(&player.shared.state).video.len() >= 3);
    let present = progress.now() + Duration::from_millis(100);
    let picked = player.take_frame_at(present).map(|frame| frame.pts);
    assert!(
        picked.is_some_and(|pts| pts >= 0.08 - 1e-9),
        "picked {picked:?}"
    );
}

#[test]
fn the_next_picture_is_due_one_frame_later_and_never_while_paused() {
    let (mut player, _) = scripted_player(None, false, 4);
    let progress = player.progress();
    progress.wait_until(|| player.take_frame().is_some());
    // Paused: no due time.
    assert!(player.next_due(progress.now()).is_none());
    player.play();
    let mut due = None;
    progress.wait_until(|| {
        due = player.next_due(progress.now());
        due.is_some()
    });
    let now = progress.now();
    let ahead = due.map(|due| due.saturating_duration_since(now));
    // The 0.04 picture, minus the decoder's slack: at most one 25 fps
    // frame away (and never past the 250 ms cap).
    assert!(
        ahead.is_some_and(|ahead| ahead <= Duration::from_millis(40)),
        "{ahead:?}"
    );
    player.pause();
    assert!(player.next_due(progress.now()).is_none());
}

#[test]
fn frame_steps_move_one_picture_while_paused() {
    let (mut player, _) = scripted_player(Some(250), false, 4);
    let progress = player.progress();
    progress.wait_until(|| player.take_frame().is_some());
    let mut stepped = None;
    progress.wait_until(|| {
        stepped = player.step_forward();
        stepped.is_some()
    });
    assert_eq!(stepped.map(|frame| frame.pts), Some(0.04));
    assert!(
        (player.position() - 0.04).abs() < 1e-9,
        "{}",
        player.position()
    );
    // Back from 0.04: a seek to just before it, so 0.0 shows next.
    player.step_back();
    let mut back = None;
    progress.wait_until(|| {
        back = player.take_frame();
        back.is_some()
    });
    assert_eq!(back.map(|frame| frame.pts), Some(0.0));
    // Playing: steps do nothing.
    player.play();
    assert!(player.step_forward().is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn ffmpeg_opens_a_path_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    if !decoder() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("quill-non-utf8-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let link = dir.join(std::ffi::OsStr::from_bytes(b"clip-\xff.mp4"));
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(fixture("clip-h264-aac.mp4"), &link).unwrap();
    assert!(link.to_str().is_none());
    let opened = super::ffi::FfiDemuxer::open(&link, &OpenOptions::viewer());
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(opened.expect("open through the link").info().width, 96);
}

/// A soundtrack whose output let go of its tap (no device at attach, or
/// the device was lost) can be tapped again once an output is up: the
/// clip does not lose its sound for the rest of its run.
#[test]
fn a_let_go_soundtrack_is_tapped_again() {
    let (mut player, _) = scripted_player(None, true, 3);
    let progress = player.progress();
    let mut tap = None;
    progress.wait_until(|| {
        tap = player.take_audio_tap();
        tap.is_some()
    });
    assert!(
        player.reattach_audio_tap().is_none(),
        "no second tap while the first is held"
    );
    assert!(!player.sound_detached(), "the tap is out and attached");
    drop(tap);
    assert!(!player.has_sound(), "the clip runs on its wall clock");
    assert!(player.sound_detached());
    let again = player.reattach_audio_tap();
    assert!(again.is_some(), "a new tap for the same sound");
    assert!(player.has_sound(), "the sound is the clock again");
    assert!(!player.sound_detached());
    assert!(player.reattach_audio_tap().is_none());
}

/// A clip with no soundtrack (or one not asked for) never reads as a
/// sound let go: the player's frame loop must not wake an output device
/// for it.
#[test]
fn a_silent_clip_has_no_detached_sound() {
    let (mut player, calls) = scripted_player(None, false, 3);
    let progress = player.progress();
    progress.wait_until(|| calls.load(Ordering::SeqCst) >= 1);
    assert!(player.take_audio_tap().is_none());
    assert!(!player.sound_detached());
}

#[test]
fn a_wake_registered_before_the_open_runs_when_the_file_opens() {
    let (player, _calls) = scripted_player(None, false, 3);
    let progress = player.progress();
    let (opened, heard) = std::sync::mpsc::channel();
    player.on_open(move || {
        let _ = opened.send(());
    });
    progress.wait_until(|| heard.try_recv().is_ok());
    // After the open it runs at once, on the caller's thread.
    let (late, heard_late) = std::sync::mpsc::channel();
    player.on_open(move || {
        let _ = late.send(());
    });
    assert!(heard_late.try_recv().is_ok());
}

/// A clip with no picture to give (a seek at or past the last one) ends the
/// wait for a picture: it does not wait out a clip that has ended. The wait
/// has no deadline, so one that ignored the end would never return.
#[test]
fn waiting_for_a_picture_ends_when_the_clip_has_none() {
    let (mut player, _calls) = scripted_player(Some(0), false, 3);
    player.wait_open_settled();
    player.wait_frame_settled();
    assert!(player.take_frame().is_none());
}

#[test]
fn waiting_for_the_open_and_the_first_picture_returns_when_they_come() {
    let (mut player, _calls) = scripted_player(None, false, 3);
    player.wait_open_settled();
    assert!(player.info().is_some());
    player.wait_frame_settled();
    assert!(player.take_frame().is_some());
}
