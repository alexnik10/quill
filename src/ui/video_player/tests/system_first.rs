//! The per-clip choice between the system's player and the decoder
//! (`system_first`), over stand-ins for both; on macOS also with what
//! AVFoundation says about real files, and the real decoder.

use crate::ui::video_player::open::decodes_for;
use crate::ui::video_player::system_first::{
    OpenDecoder, Refusal, SystemAnswer, SystemFirst, SystemPlayer,
};
use crate::ui::video_player::transport::{BackendStatus, EngineHealth, Flow, Want};
use crate::ui::video_player::{
    Backend, ErrorKind, PlayState, PlayerError, Present, Pulled, Purpose, VideoPlayer,
};
use gpui_kit::TestAppContext;
use quill::clock::Instant;
use quill::video_decode::{FailureCause, failure_cause, no_decoder_error};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// What the stand-in system says when it is asked.
#[derive(Clone, Copy, Default)]
enum Says {
    #[default]
    Reading,
    Plays,
    Cannot,
    /// The file didn't open, so no size was read.
    CannotOpen,
}

#[derive(Default)]
struct Log {
    calls: Vec<String>,
    says: Says,
    open: bool,
    wake: Option<Box<dyn FnOnce() + Send>>,
}

type Shared = Rc<RefCell<Log>>;

struct StandIn(Shared);

impl StandIn {
    fn note(&self, call: String) {
        self.0.borrow_mut().calls.push(call);
    }
}

fn refusal() -> Refusal {
    Refusal {
        error: PlayerError::new(ErrorKind::Decode, no_decoder_error("av1")),
        size: Some((96, 64)),
    }
}

impl Backend for StandIn {
    fn status(&mut self) -> BackendStatus {
        BackendStatus {
            health: if self.0.borrow().open {
                EngineHealth::Open(Flow::Steady)
            } else {
                EngineHealth::NotOpen
            },
            duration: Some(10.0),
            ..BackendStatus::default()
        }
    }
    fn sync(&mut self, want: Want) {
        if want.playing {
            self.note("play".into());
        }
    }
    fn seek(&mut self, secs: f64) {
        self.note(format!("seek {secs}"));
    }
    fn set_volume(&mut self, volume: f32) {
        self.note(format!("volume {volume}"));
    }
    fn step_frame(&mut self, _forward: bool) {}
    fn take_picture(&mut self, _present: &Present) -> Pulled {
        Pulled::default()
    }
    fn next_due(&self, _now: Instant, _interval: Duration) -> Option<Instant> {
        None
    }
    fn error(&self) -> Option<PlayerError> {
        None
    }
    fn on_open(&mut self, wake: Box<dyn FnOnce() + Send>) -> bool {
        self.0.borrow_mut().wake = Some(wake);
        true
    }
}

impl SystemPlayer for StandIn {
    fn answer(&mut self) -> Option<SystemAnswer> {
        match self.0.borrow().says {
            Says::Reading => None,
            Says::Plays => Some(SystemAnswer::Plays),
            Says::Cannot => Some(SystemAnswer::Cannot(refusal())),
            Says::CannotOpen => Some(SystemAnswer::Cannot(Refusal {
                size: None,
                ..refusal()
            })),
        }
    }
    fn let_go(self: Box<Self>) {
        self.note("let go".into());
    }
}

/// A system stand-in, a decoder stand-in, and the choice between them.
fn choice() -> (SystemFirst, Shared, Shared) {
    let system = Shared::default();
    let decoder = Shared::default();
    let opened = decoder.clone();
    let open: OpenDecoder = Box::new(move |size| {
        opened.borrow_mut().calls.push(format!("open {size:?}"));
        Some(Box::new(StandIn(opened)) as Box<dyn Backend>)
    });
    let first = SystemFirst::new(Box::new(StandIn(system.clone())), open);
    (first, system, decoder)
}

fn playing() -> Want {
    Want {
        playing: true,
        rate: 1.0,
    }
}

#[test]
fn a_clip_the_system_plays_stays_on_it() {
    let (mut first, system, decoder) = choice();
    system.borrow_mut().open = true;
    // Still reading: opening, and not told to play yet.
    assert_eq!(first.status().health, EngineHealth::NotOpen);
    first.sync(playing());
    assert!(system.borrow().calls.is_empty());

    system.borrow_mut().says = Says::Plays;
    assert_eq!(first.status().health, EngineHealth::Open(Flow::Steady));
    first.sync(playing());
    assert_eq!(system.borrow().calls, ["play"]);
    assert!(decoder.borrow().calls.is_empty(), "no decoder is opened");
    assert!(!first.fell_back() && !first.handed_over());
}

#[test]
fn a_refused_clip_goes_to_the_decoder_with_what_was_asked() {
    let (mut first, system, decoder) = choice();
    first.set_volume(0.5);
    first.seek(2.0);
    first.sync(playing());
    system.borrow_mut().says = Says::Cannot;
    assert_eq!(first.status().health, EngineHealth::NotOpen);
    assert_eq!(system.borrow().calls, ["volume 0.5", "seek 2", "let go"]);
    assert_eq!(
        decoder.borrow().calls,
        ["open Some((96, 64))", "volume 0.5", "seek 2"]
    );
    assert!(first.handed_over() && first.fell_back());
    assert!(first.error().is_none(), "the refusal is not a failure");
    assert!(first.on_open(Box::new(|| {})));
    assert!(!first.handed_over() && first.fell_back());
    first.sync(playing());
    assert_eq!(
        decoder.borrow().calls.last().map(String::as_str),
        Some("play")
    );
}

#[test]
fn a_clip_neither_plays_says_why() {
    let system = Shared::default();
    system.borrow_mut().says = Says::Cannot;
    let mut first = SystemFirst::new(Box::new(StandIn(system)), Box::new(|_| None));
    assert_eq!(first.status().health, EngineHealth::Failed);
    let error = first.error().expect("a reason");
    assert_eq!(
        failure_cause(&error.detail),
        FailureCause::Format("AV1".into())
    );
}

#[test]
fn software_decoding_leaves_large_inline_clips_to_the_viewer() {
    let inline = Purpose::Inline { max_edge: 640 };
    assert!(decodes_for(inline, Some((1920, 1080))));
    assert!(decodes_for(inline, None));
    assert!(!decodes_for(inline, Some((2560, 1440))));
    assert!(decodes_for(Purpose::Viewer, Some((3840, 2160))));
}

#[test]
fn the_messages_size_stands_in_when_the_system_read_none() {
    for (says, size) in [
        (Says::CannotOpen, "open Some((3840, 2160))"),
        (Says::Cannot, "open Some((96, 64))"),
    ] {
        let (mut first, system, decoder) = choice();
        first.expect_size((3840, 2160));
        system.borrow_mut().says = says;
        first.status();
        assert_eq!(decoder.borrow().calls, [size]);
    }
}

/// The system answers, the player hands over, and the decoder opens later:
/// the player must be woken for that second open too.
#[gpui_kit::test]
fn the_player_waits_for_the_decoders_open(cx: &mut TestAppContext) {
    let (first, system, decoder) = choice();
    let player = VideoPlayer::from_backend(Box::new(first), None);
    let waiting = cx.update(|cx| player.await_open(cx));
    player.play();

    system.borrow_mut().says = Says::Cannot;
    let wake = system.borrow_mut().wake.take().expect("registered");
    wake();
    cx.run_until_parked();
    assert_eq!(player.state(), PlayState::NotOpen);
    assert!(player.fell_back());

    decoder.borrow_mut().open = true;
    let wake = decoder.borrow_mut().wake.take().expect("waits again");
    wake();
    cx.run_until_parked();
    assert_eq!(player.state(), PlayState::Playing);
    assert_eq!(
        decoder.borrow().calls.last().map(String::as_str),
        Some("play")
    );
    drop(waiting);
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::ui::video_player::avplayer_stream::StreamResourceLoader;
    use crate::ui::video_player::backend_ffmpeg::FfmpegBackend;
    use crate::ui::video_player::system_video::{asset_of, undecodable_video};
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_av_foundation::AVURLAsset;
    use quill::ids::FileId;
    use quill::telegram::envelope::{LocalFileState, ParsedFile};
    use quill::video_stream::StreamBuffer;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// A system player that answers what AVFoundation says about `asset`.
    /// (The real one needs the main thread, which tests are not on.)
    struct AssetSystem(StandIn, Retained<AVURLAsset>);

    impl Backend for AssetSystem {
        fn status(&mut self) -> BackendStatus {
            self.0.status()
        }
        fn sync(&mut self, want: Want) {
            self.0.sync(want);
        }
        fn seek(&mut self, secs: f64) {
            self.0.seek(secs);
        }
        fn set_volume(&mut self, volume: f32) {
            self.0.set_volume(volume);
        }
        fn step_frame(&mut self, _forward: bool) {}
        fn take_picture(&mut self, _present: &Present) -> Pulled {
            Pulled::default()
        }
        fn next_due(&self, _now: Instant, _interval: Duration) -> Option<Instant> {
            None
        }
        fn error(&self) -> Option<PlayerError> {
            None
        }
    }

    impl SystemPlayer for AssetSystem {
        fn answer(&mut self) -> Option<SystemAnswer> {
            Some(match undecodable_video(&self.1) {
                Some(video) => SystemAnswer::Cannot(Refusal {
                    error: PlayerError::new(ErrorKind::Decode, no_decoder_error(&video.codec)),
                    size: video.size,
                }),
                None => SystemAnswer::Plays,
            })
        }
        fn let_go(self: Box<Self>) {}
    }

    /// `false` where the AV1 path has nothing to prove: no decoder built, or
    /// a Mac that decodes AV1 itself (M3 and later).
    fn av1_needs_the_decoder() -> bool {
        quill::video_decode::available()
            && undecodable_video(&asset_of(&fixture("clip-av1-aac.mp4"))).is_some()
    }

    /// Settle onto the decoder, wait for its open, and take a picture.
    fn first_picture(first: &mut SystemFirst, opened: &mpsc::Receiver<()>) -> (u32, u32) {
        opened.recv().expect("the decoder opens");
        assert_eq!(first.status().health, EngineHealth::Open(Flow::Steady));
        first.sync(playing());
        loop {
            let present = Present {
                at: Instant::now(),
                host_time: None,
            };
            if let Some(picture) = first.take_picture(&present).picture {
                return picture.size();
            }
            assert_eq!(first.error(), None);
            std::thread::yield_now();
        }
    }

    fn over(
        asset_name: &str,
        open: impl FnOnce() -> FfmpegBackend + 'static,
    ) -> (SystemFirst, mpsc::Receiver<()>) {
        let system = AssetSystem(StandIn(Shared::default()), asset_of(&fixture(asset_name)));
        let mut first = SystemFirst::new(
            Box::new(system),
            Box::new(move |_| Some(Box::new(open()) as Box<dyn Backend>)),
        );
        first.status();
        assert!(first.handed_over());
        let (signal, opened) = mpsc::channel();
        first.on_open(Box::new(move || {
            let _ = signal.send(());
        }));
        (first, opened)
    }

    #[test]
    fn avfoundation_says_which_video_it_can_decode() {
        assert!(undecodable_video(&asset_of(&fixture("clip-h264-aac.mp4"))).is_none());
        // M3 and later decode AV1 themselves and say so.
        if let Some(video) = undecodable_video(&asset_of(&fixture("clip-av1-aac.mp4"))) {
            assert_eq!(video.codec, "av1");
            assert_eq!(video.size, Some((96, 64)));
        }
    }

    #[test]
    fn an_av1_clip_macos_cannot_decode_plays_through_the_decoder() {
        if !av1_needs_the_decoder() {
            return;
        }
        let path = fixture("clip-av1-aac.mp4");
        let (mut first, opened) = over("clip-av1-aac.mp4", move || {
            // Muted, so the test opens no sound device.
            FfmpegBackend::open(&path, Purpose::ViewerLoop).expect("open")
        });
        assert_eq!(first_picture(&mut first, &opened), (96, 64));
    }

    fn downloaded(path: &Path, total: u64, prefix: u64) -> ParsedFile {
        let done = prefix == total;
        ParsedFile {
            id: FileId(1),
            size: total as i64,
            expected_size: total as i64,
            remote_unique_id: "r".into(),
            local: LocalFileState::from_parts(
                path.to_str().expect("utf8 path"),
                true,
                !done,
                done,
                prefix as i64,
            )
            .with_prefix(0, prefix as i64),
        }
    }

    #[test]
    fn an_av1_clip_still_downloading_plays_through_the_decoder() {
        if !av1_needs_the_decoder() {
            return;
        }
        let path = fixture("clip-av1-aac.mp4");
        let total = std::fs::metadata(&path).expect("fixture").len();
        let stream = StreamBuffer::new(FileId(1), total, "video/mp4");
        let (wake, woken) = mpsc::channel();
        stream.set_need_data_wake(Box::new(move |_| {
            let _ = wake.send(());
        }));
        stream.on_file_update(&downloaded(&path, total, 1000));
        let reader = stream.clone();
        let (mut first, opened) = over("clip-av1-aac.mp4", move || {
            FfmpegBackend::open_stream(reader, Purpose::ViewerLoop).expect("open")
        });
        woken.recv().expect("asks for more");
        stream.on_file_update(&downloaded(&path, total, total));
        assert_eq!(first_picture(&mut first, &opened), (96, 64));
    }

    #[test]
    fn the_system_loader_hands_its_download_on() {
        // SAFETY: the marker is a token here; creating the asset and naming
        // its delegate's queue are safe on any thread.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        let attach = || {
            let stream = StreamBuffer::new(FileId(2), 4096, "video/mp4");
            let (asset, loader) = StreamResourceLoader::attach(stream.clone(), mtm);
            (stream, asset, loader)
        };
        let (kept, _asset, loader) = attach();
        loader.leave_stream();
        assert!(!kept.is_canceled(), "the decoder reads on");
        let (dropped, _asset, loader) = attach();
        drop(loader);
        assert!(dropped.is_canceled());
    }
}
