use super::*;

fn clip() -> BackgroundClip {
    BackgroundClip {
        source: PathBuf::from("in.mp4"),
        info: VideoSource {
            duration_ms: 90_000,
            width: 1920,
            height: 1080,
            has_audio: true,
            ..VideoSource::default()
        },
        trim: VideoTrim {
            from_ms: 2_000,
            till_ms: 12_000,
            volume: 0.5,
        },
        turns: 1,
        flipped: false,
        rect: Rect {
            x: -10.0,
            y: 300.0,
            w: 1080.0,
            h: 1920.0,
        },
    }
}

fn job() -> StoryVideoJob {
    StoryVideoJob {
        under: PathBuf::from("under.png"),
        background: Some(clip()),
        layers: vec![Layer::Picture(PathBuf::from("over.png"))],
        min_length_ms: 0,
    }
}

fn gif(loop_ms: i64) -> ClipLayer {
    ClipLayer {
        source: PathBuf::from("gif.mp4"),
        loop_ms,
        center: (540.0, 960.0),
        size: (540.0, 300.0),
        rotation: 30.0,
        flipped: true,
        round: false,
        volume: 0.0,
    }
}

#[test]
fn a_new_video_keeps_its_first_minute() {
    assert_eq!(VideoTrim::opening(90_000).till_ms, 60_000);
    assert_eq!(VideoTrim::opening(5_000).till_ms, 5_000);
    let long = VideoTrim {
        from_ms: 10_000,
        till_ms: 85_000,
        volume: 2.0,
    }
    .clamped(90_000);
    assert_eq!(
        (long.from_ms, long.till_ms, long.volume),
        (10_000, 70_000, 1.0)
    );
}

#[test]
fn the_clip_is_trimmed_turned_and_placed_on_the_backdrop() {
    let args = job().args(Path::new("out.mp4"));
    let at = |flag: &str| args.iter().position(|arg| arg == flag);
    let ss = at("-ss").expect("seeks");
    assert_eq!(args.get(ss + 1).map(String::as_str), Some("2.000"));
    assert_eq!(args.get(ss + 3).map(String::as_str), Some("10.000"));
    let graph = args
        .iter()
        .find(|arg| arg.contains("overlay"))
        .expect("a filter graph");
    assert!(graph.contains("transpose=1,scale=720:1280"), "{graph}");
    assert!(graph.contains("overlay=-7:200"), "{graph}");
    assert!(graph.contains("[s1][2:v]overlay=0:0"), "{graph}");
    assert!(graph.contains("volume=0.500"), "{graph}");
    assert_eq!(args.last().map(String::as_str), Some("out.mp4"));
}

#[test]
fn a_silent_or_muted_clip_has_no_sound() {
    let muted = StoryVideoJob {
        background: Some(BackgroundClip {
            trim: VideoTrim {
                volume: 0.0,
                ..clip().trim
            },
            ..clip()
        }),
        layers: Vec::new(),
        ..job()
    };
    let args = muted.args(Path::new("out.mp4"));
    assert!(args.iter().any(|arg| arg == "-an"));
    assert!(!args.iter().any(|arg| arg.contains("[2:v]")));
}

#[test]
fn only_an_untouched_story_shaped_mp4_posts_as_is() {
    let fitted = Rect {
        x: 0.0,
        y: 0.0,
        w: 1080.0,
        h: 1920.0,
    };
    let plain_clip = BackgroundClip {
        info: VideoSource {
            duration_ms: 20_000,
            width: 720,
            height: 1280,
            ..VideoSource::default()
        },
        trim: VideoTrim::opening(20_000),
        turns: 0,
        rect: fitted,
        ..clip()
    };
    let plain = StoryVideoJob {
        background: Some(plain_clip.clone()),
        layers: Vec::new(),
        ..job()
    };
    assert!(posts_as_is(&plain, fitted));
    let mov = StoryVideoJob {
        background: Some(BackgroundClip {
            source: PathBuf::from("a.mov"),
            ..plain_clip.clone()
        }),
        ..plain.clone()
    };
    assert!(!posts_as_is(&mov, fitted));
    let drawn = StoryVideoJob {
        layers: vec![Layer::Picture(PathBuf::from("over.png"))],
        ..plain.clone()
    };
    assert!(!posts_as_is(&drawn, fitted));
    let trimmed = StoryVideoJob {
        background: Some(BackgroundClip {
            trim: VideoTrim {
                from_ms: 1_000,
                ..plain_clip.trim
            },
            ..plain_clip
        }),
        ..plain
    };
    assert!(!posts_as_is(&trimmed, fitted));
}

#[test]
fn a_round_video_mixes_its_sound_with_the_video() {
    let round = ClipLayer {
        round: true,
        volume: 1.0,
        ..gif(5_000)
    };
    let args = StoryVideoJob {
        layers: vec![Layer::Clip(round)],
        ..job()
    }
    .args(Path::new("out.mp4"));
    let graph = args
        .iter()
        .find(|arg| arg.contains("overlay"))
        .expect("a filter graph");
    assert!(graph.contains("geq="), "{graph}");
    assert!(
        graph.contains(
            "[1:a]volume=0.500[a1];[2:a]volume=1.000[a2];[a1][a2]amix=inputs=2:normalize=0[a]"
        ),
        "{graph}"
    );
    assert!(args.iter().any(|arg| arg == "[a]"));
}

#[test]
fn a_photo_story_with_gifs_lasts_its_longest_loop() {
    let still = |layers| StoryVideoJob {
        under: PathBuf::from("under.png"),
        background: None,
        layers,
        min_length_ms: 0,
    };
    assert_eq!(
        still(vec![Layer::Clip(gif(2_500)), Layer::Clip(gif(4_000))]).length_ms(),
        4_000
    );
    assert_eq!(still(vec![Layer::Clip(gif(300))]).length_ms(), 1_000);
    assert_eq!(still(vec![Layer::Clip(gif(90_000))]).length_ms(), 60_000);
}

#[test]
fn music_makes_a_photo_story_last_as_long_as_the_track() {
    let job = StoryVideoJob {
        under: PathBuf::from("under.png"),
        background: None,
        layers: vec![Layer::Clip(gif(3_000))],
        min_length_ms: 25_000,
    };
    assert_eq!(job.length_ms(), 25_000);
}

#[test]
fn a_gif_loops_turned_and_mirrored_at_its_centre_between_the_pictures() {
    let job = StoryVideoJob {
        under: PathBuf::from("under.png"),
        background: None,
        layers: vec![
            Layer::Picture(PathBuf::from("below.png")),
            Layer::Clip(gif(3_000)),
            Layer::Picture(PathBuf::from("above.png")),
        ],
        min_length_ms: 0,
    };
    let args = job.args(Path::new("out.mp4"));
    let looped = args
        .iter()
        .position(|arg| arg == "-stream_loop")
        .expect("loops");
    assert_eq!(args.get(looped + 3).map(String::as_str), Some("gif.mp4"));
    assert!(args.iter().any(|arg| arg == "-an"));
    let graph = args
        .iter()
        .find(|arg| arg.contains("overlay"))
        .expect("a filter graph");
    assert!(graph.contains("[s0][1:v]overlay=0:0[s1]"), "{graph}");
    assert!(
        graph.contains("[2:v]scale=360:200,setsar=1,hflip,format=rgba,rotate=0.523599"),
        "{graph}"
    );
    assert!(
        graph.contains("[s1][c2]overlay=x=360-overlay_w/2:y=640-overlay_h/2[s2]"),
        "{graph}"
    );
    assert!(
        graph.contains("[s2][3:v]overlay=0:0[s3];[s3]format=yuv420p[v]"),
        "{graph}"
    );
    let length = args.iter().rposition(|arg| arg == "-t").expect("a length");
    assert_eq!(args.get(length + 1).map(String::as_str), Some("3.000"));
}

/// Where ffmpeg with an H.264 encoder is installed: a real compose comes
/// out story-sized and as long as the kept range.
#[cfg(feature = "ui")]
#[test]
fn ffmpeg_composes_a_story_from_a_generated_clip() {
    let dir = std::env::temp_dir().join(format!("quill-story-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let clip = dir.join("source.mp4");
    let made = crate::media_tools::command("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=640x480:rate=15",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&clip)
        .output()
        .is_ok_and(|out| out.status.success());
    let Some(info) = made
        .then(|| crate::video_edit::probe_source(&clip))
        .flatten()
    else {
        return;
    };
    let under = dir.join("under.png");
    image::RgbaImage::from_pixel(720, 1280, image::Rgba([20, 30, 40, 255]))
        .save(&under)
        .expect("backdrop");
    let frames = loop_frames(&clip, 64, 5, 1_000).expect("the clip cuts into frames");
    assert!((4..=6).contains(&frames.len()), "{}", frames.len());
    assert!(
        frames
            .iter()
            .all(|frame| frame.width() == 64 && frame.height() == 48)
    );
    let gif_clip = clip.clone();
    let job = StoryVideoJob {
        under,
        background: Some(BackgroundClip {
            source: clip,
            info,
            trim: VideoTrim {
                from_ms: 500,
                till_ms: 2_000,
                volume: 0.8,
            },
            turns: 0,
            flipped: true,
            rect: Rect {
                x: 0.0,
                y: 555.0,
                w: 1080.0,
                h: 810.0,
            },
        }),
        layers: vec![Layer::Clip(ClipLayer {
            source: gif_clip,
            round: true,
            volume: 0.5,
            ..gif(1_000)
        })],
        min_length_ms: 0,
    };
    let output = job.compose(&dir, "story.mp4").expect("the story composes");
    let story = crate::video_edit::probe_source(&output).expect("the story reads");
    assert_eq!((story.width, story.height), (OUTPUT_WIDTH, OUTPUT_HEIGHT));
    assert!((1400..=1700).contains(&story.duration_ms), "{story:?}");
    assert!(story.has_audio);
    let _ = std::fs::remove_dir_all(&dir);
}
