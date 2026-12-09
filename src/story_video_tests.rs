use super::*;

fn job() -> StoryVideoJob {
    StoryVideoJob {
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
        under: PathBuf::from("under.png"),
        over: Some(PathBuf::from("over.png")),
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
    assert!(graph.contains("[2:v]overlay=0:0"), "{graph}");
    assert!(graph.contains("volume=0.500"), "{graph}");
    assert_eq!(args.last().map(String::as_str), Some("out.mp4"));
}

#[test]
fn a_silent_or_muted_clip_has_no_sound() {
    let muted = StoryVideoJob {
        trim: VideoTrim {
            volume: 0.0,
            ..job().trim
        },
        over: None,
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
    let plain = StoryVideoJob {
        info: VideoSource {
            duration_ms: 20_000,
            width: 720,
            height: 1280,
            ..VideoSource::default()
        },
        trim: VideoTrim::opening(20_000),
        turns: 0,
        rect: fitted,
        over: None,
        ..job()
    };
    assert!(posts_as_is(&plain, fitted, Path::new("a.mp4")));
    assert!(!posts_as_is(&plain, fitted, Path::new("a.mov")));
    let drawn = StoryVideoJob {
        over: Some(PathBuf::from("over.png")),
        ..plain.clone()
    };
    assert!(!posts_as_is(&drawn, fitted, Path::new("a.mp4")));
    let trimmed = StoryVideoJob {
        trim: VideoTrim {
            from_ms: 1_000,
            ..plain.trim
        },
        ..plain
    };
    assert!(!posts_as_is(&trimmed, fitted, Path::new("a.mp4")));
}

/// Where ffmpeg with an H.264 encoder is installed: a real compose comes
/// out story-sized and as long as the kept range.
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
    let job = StoryVideoJob {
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
        under,
        over: None,
    };
    let output = job.compose(&dir, "story.mp4").expect("the story composes");
    let story = crate::video_edit::probe_source(&output).expect("the story reads");
    assert_eq!((story.width, story.height), (OUTPUT_WIDTH, OUTPUT_HEIGHT));
    assert!((1400..=1700).contains(&story.duration_ms), "{story:?}");
    assert!(story.has_audio);
    let _ = std::fs::remove_dir_all(&dir);
}
