//! Voice notes: 5-bit waveform (TDLib `bytes`) and a local OGG capture.
//!
//! Waveform packing matches tdesktop `documentWaveformEncode5bit` /
//! `documentWaveformDecode` (5-bit samples, MSB first). TDLib 1.8.67
//! `voiceNote.waveform` and `inputVoiceNote.waveform` are that byte string.
//!
//! Capture runs in-process on every platform: cpal reads the default
//! microphone ([`crate::voice_input`]) and a pure-Rust Opus encoder writes
//! the OGG ([`crate::voice_opus`]). No ffmpeg, no libopus.
#![deny(clippy::indexing_slicing)]

use crate::clock::Instant;
use crate::locks::LockExt;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// tdesktop voice waveform is a short run of 5-bit bars (often about 100).
pub const WAVEFORM_BAR_CAP: usize = 64;

pub fn format_voice_duration(seconds: i32) -> String {
    let seconds = seconds.max(0);
    let minutes = seconds / 60;
    let rest = seconds % 60;
    format!("{minutes}:{rest:02}")
}

/// Pack amplitudes `0..=31` into TDLib / Telegram 5-bit waveform bytes.
pub fn encode_waveform_5bit(samples: &[u8]) -> Vec<u8> {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = Vec::with_capacity((samples.len() * 5).div_ceil(8));
    for sample in samples {
        bits = (bits << 5) | u32::from(sample & 0x1F);
        bit_count += 5;
        while bit_count >= 8 {
            bit_count -= 8;
            out.push(((bits >> bit_count) & 0xFF) as u8);
        }
    }
    if bit_count > 0 {
        out.push(((bits << (8 - bit_count)) & 0xFF) as u8);
    }
    out
}

/// Inverse of [`encode_waveform_5bit`]. Padding bits shorter than 5 are dropped.
pub fn decode_waveform_5bit(encoded: &[u8]) -> Vec<u8> {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = Vec::with_capacity(encoded.len() * 8 / 5);
    for &byte in encoded {
        bits = (bits << 8) | u32::from(byte);
        bit_count += 8;
        while bit_count >= 5 {
            bit_count -= 5;
            out.push(((bits >> bit_count) & 0x1F) as u8);
        }
    }
    out
}

pub fn waveform_base64(samples: &[u8]) -> String {
    STANDARD.encode(encode_waveform_5bit(samples))
}

pub fn waveform_bars_from_bytes(encoded: &[u8]) -> Vec<u8> {
    decode_waveform_5bit(encoded)
}

/// Finished capture ready for `inputMessageVoiceNote`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceDraft {
    pub path: PathBuf,
    pub duration_secs: i32,
    pub bars: Vec<u8>,
}

impl VoiceDraft {
    pub fn waveform_b64(&self) -> String {
        waveform_base64(&self.bars)
    }
}

/// tdesktop `Player::kWaveformSamplesCount`: bars in a sent waveform.
pub const WAVEFORM_SAMPLES: usize = 100;

/// tdesktop `CollectWaveform`: per-10 ms peaks (`peak / 256`) squeezed to
/// `count` bars, scaled against 1.8× their mean (at least 2500) so a quiet
/// recording still fills the bubble. Fewer levels than bars keep one bar
/// per level.
pub fn collect_waveform(levels: &[u8], count: usize) -> Vec<u8> {
    if levels.is_empty() || count == 0 {
        return Vec::new();
    }
    let peaks: Vec<u32> = if levels.len() >= count {
        let mut peaks = Vec::with_capacity(count);
        let (mut peak, mut sum) = (0u32, 0usize);
        for &level in levels {
            peak = peak.max(u32::from(level) * 256);
            sum += count;
            if sum >= levels.len() {
                sum -= levels.len();
                peaks.push(peak);
                peak = 0;
            }
        }
        peaks
    } else {
        levels.iter().map(|&level| u32::from(level) * 256).collect()
    };
    let mean = peaks.iter().map(|&p| u64::from(p)).sum::<u64>() as f64 / peaks.len() as f64;
    let top = ((mean * 1.8) as u32).max(2500);
    peaks
        .iter()
        .map(|&peak| (peak.min(top) * 31 / top).min(31) as u8)
        .collect()
}

/// Recordings: `{media_cache_base}/captures`, created 0700. A sent voice
/// or video message keeps pointing at its recording, so it plays from here.
pub fn capture_root() -> PathBuf {
    crate::local_path::media_cache_base().join("captures")
}

/// `roots` plus the recordings folder, for display/playback sandboxing.
pub fn with_capture_root(mut roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let root = capture_root();
    crate::local_path::ensure_private_dir(&root);
    roots.push(root);
    roots
}

/// A new recording's file: `{capture_root}/quill-{kind}-{pid}-{nanos}.{ext}`.
pub(crate) fn capture_path(kind: &str, ext: &str) -> PathBuf {
    let root = capture_root();
    crate::local_path::ensure_private_dir(&root);
    root.join(format!(
        "quill-{kind}-{}-{}.{ext}",
        std::process::id(),
        crate::clock::SystemTime::now()
            .duration_since(crate::clock::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

/// Recording time that stops while paused.
#[derive(Debug, Clone, Copy)]
pub struct RunClock {
    done: Duration,
    since: Option<Instant>,
}

impl RunClock {
    /// A clock that starts running at `now`.
    pub fn started_at(now: Instant) -> Self {
        Self {
            done: Duration::ZERO,
            since: Some(now),
        }
    }

    pub fn is_running(&self) -> bool {
        self.since.is_some()
    }

    pub fn pause_at(&mut self, now: Instant) {
        if let Some(since) = self.since.take() {
            self.done += now.saturating_duration_since(since);
        }
    }

    pub fn resume_at(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    pub fn elapsed_at(&self, now: Instant) -> Duration {
        self.done
            + self
                .since
                .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }
}

/// What the capture asks of its encoder thread.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
#[derive(Default)]
struct Control {
    /// The pause handshake, one of [`Handshake`] (see there).
    handshake: AtomicU8,
    /// Why the encoder thread ended before the microphone closed.
    ended: Mutex<Option<String>>,
}

/// Where the pause handshake between the capture and its encoder thread
/// stands. One atomic, moved by compare-exchange from the side that owns
/// each step, so the two sides never disagree and a dead encoder is a
/// stage too.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Handshake {
    /// Recording: the thread encodes what it hears.
    Recording = 0,
    /// Paused: the thread drops audio and flushes what it has so the file
    /// can be played.
    PauseAsked = 1,
    /// The thread has flushed the file since the pause.
    Flushed = 2,
    /// The encoder thread failed: no pause will ever be answered.
    Failed = 3,
}

/// What the encoder thread does to follow the capture's pause.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
enum PauseStep {
    /// Flush the file so it can be played.
    Flush,
    /// Carry on encoding.
    Resume,
}

#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
impl Handshake {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::PauseAsked,
            2 => Self::Flushed,
            3 => Self::Failed,
            _ => Self::Recording,
        }
    }
}

#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
impl Control {
    fn stage(&self) -> Handshake {
        Handshake::from_u8(self.handshake.load(std::sync::atomic::Ordering::Acquire))
    }

    /// Move from `from` to `to`; `false` when the other side moved first.
    fn advance(&self, from: Handshake, to: Handshake) -> bool {
        self.handshake
            .compare_exchange(
                from as u8,
                to as u8,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    }

    /// The capture asks for a pause (a failed encoder stays failed).
    fn ask_pause(&self) {
        self.advance(Handshake::Recording, Handshake::PauseAsked);
    }

    /// The capture carries on recording.
    fn ask_resume(&self) {
        if !self.advance(Handshake::PauseAsked, Handshake::Recording) {
            self.advance(Handshake::Flushed, Handshake::Recording);
        }
    }

    /// The encoder thread's side of the handshake, once per loop: follow
    /// the capture into or out of a pause (`paused` is what the thread has
    /// done so far), and answer a pause with `Flushed`. A resume and a new
    /// pause inside one receive timeout leave the thread already paused
    /// with the stage back at `PauseAsked`; it still has to answer.
    fn follow_pause<E>(
        &self,
        paused: &mut bool,
        mut act: impl FnMut(PauseStep) -> Result<(), E>,
    ) -> Result<(), E> {
        let want = matches!(self.stage(), Handshake::PauseAsked | Handshake::Flushed);
        if want != *paused {
            *paused = want;
            act(if want {
                PauseStep::Flush
            } else {
                PauseStep::Resume
            })?;
        }
        if *paused {
            self.advance(Handshake::PauseAsked, Handshake::Flushed);
        }
        Ok(())
    }

    /// The encoder ended with a failure.
    fn fail(&self) {
        self.handshake.store(
            Handshake::Failed as u8,
            std::sync::atomic::Ordering::Release,
        );
    }
}

/// A running microphone capture: the recording clock, the cpal stream, the
/// encoder thread it feeds, and how many samples have been encoded. Pausing
/// and resuming move the clock, the encoder handshake and the stream in one
/// place ([`Live::pause`], [`Live::resume`]); whether it is paused is the
/// clock's answer.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
struct Live {
    clock: RunClock,
    mic: crate::voice_input::MicStream,
    /// `None` from `join` means the encoder panicked.
    worker: std::thread::JoinHandle<Option<Result<u64, String>>>,
    samples: Arc<std::sync::atomic::AtomicU64>,
    control: Arc<Control>,
}

#[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
struct Live {
    #[allow(dead_code)]
    clock: RunClock,
}

impl Live {
    /// Stop listening: the clock stops, the encoder is asked to flush and
    /// the microphone is released.
    fn pause(&mut self, now: Instant) {
        if !self.clock.is_running() {
            return;
        }
        self.clock.pause_at(now);
        #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
        {
            self.control.ask_pause();
            self.mic.pause();
        }
    }

    /// Carry on recording after [`Self::pause`].
    fn resume(&mut self, now: Instant) {
        if self.clock.is_running() {
            return;
        }
        self.clock.resume_at(now);
        #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
        {
            self.control.ask_resume();
            self.mic.play();
        }
    }

    /// Paused, and the encoder has flushed the file so it can be played.
    fn preview_ready(&self) -> bool {
        #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
        {
            !self.clock.is_running() && self.control.stage() == Handshake::Flushed
        }
        #[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
        {
            !self.clock.is_running()
        }
    }
}

/// Seconds without a single sample before the microphone counts as dead
/// (a refused permission can deliver nothing instead of an error).
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
const NO_AUDIO_SECS: u64 = 3;

/// In-progress microphone capture (tdesktop `VoiceRecordBar`): the default
/// input is encoded to Opus OGG in-process while 10 ms levels feed the
/// live waveform.
pub struct VoiceCapture {
    recording: Recording,
    source: Source,
    /// Bars shown while recording (the waveform so far).
    pub bars: Vec<u8>,
    levels: Arc<Mutex<Vec<u8>>>,
}

/// Where a capture's audio comes from.
enum Source {
    /// The microphone, until it is closed.
    #[cfg_attr(any(not(feature = "ui"), target_arch = "wasm32"), allow(dead_code))]
    Live(Live),
    /// A screenshot fixture of this length: no microphone, and its file is
    /// not deleted on Cancel.
    Fixture { seconds: i32, clock: RunClock },
    /// The microphone was closed.
    Closed,
}

impl VoiceCapture {
    /// Start recording the default microphone.
    #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
    pub fn start() -> Result<Self, String> {
        use std::io::BufWriter;
        use std::sync::atomic::{AtomicU64, Ordering};

        let path = capture_path("voice", "ogg");
        let file = fs::File::create(&path).map_err(|err| err.to_string())?;
        let mut encoder = crate::voice_opus::VoiceEncoder::new(BufWriter::new(file))?;
        let (sender, receiver) = std::sync::mpsc::channel::<Vec<f32>>();
        let mic = match crate::voice_input::open_default(sender) {
            Ok(mic) => mic,
            Err(err) => {
                let _ = fs::remove_file(&path);
                return Err(err);
            }
        };
        let levels = Arc::new(Mutex::new(Vec::new()));
        let samples = Arc::new(AtomicU64::new(0));
        let control = Arc::new(Control::default());
        let worker = {
            let (levels, samples, control) = (levels.clone(), samples.clone(), control.clone());
            crate::thread_guard::spawn_guarded("quill-voice-encoder", move || {
                let result = (|| -> Result<u64, String> {
                    let mut sent = 0;
                    let mut paused = false;
                    // Ends when the stream (the only sender) is dropped.
                    loop {
                        let chunk = match receiver.recv_timeout(Duration::from_millis(30)) {
                            Ok(chunk) => Some(chunk),
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                        control.follow_pause(&mut paused, |step| match step {
                            PauseStep::Flush => encoder.pause(),
                            PauseStep::Resume => {
                                encoder.resume();
                                Ok(())
                            }
                        })?;
                        let Some(chunk) = chunk.filter(|_| !paused) else {
                            continue;
                        };
                        encoder.push(&chunk)?;
                        samples.store(encoder.samples() as u64, Ordering::Relaxed);
                        if let Some(fresh) = encoder.levels().get(sent..)
                            && !fresh.is_empty()
                            && let Ok(mut shared) = levels.lock()
                        {
                            shared.extend_from_slice(fresh);
                            sent = encoder.levels().len();
                        }
                    }
                    let total = encoder.samples() as u64;
                    encoder.finish()?;
                    Ok(total)
                })();
                if let Err(reason) = &result {
                    control.fail();
                    *control.ended.lock_or_recover() = Some(reason.clone());
                }
                result
            })
        };
        let worker = match worker {
            Ok(worker) => worker,
            Err(err) => {
                drop(mic);
                let _ = fs::remove_file(&path);
                return Err(err.to_string());
            }
        };
        Ok(Self {
            recording: Recording::Ours(path),
            source: Source::Live(Live {
                clock: RunClock::started_at(Instant::now()),
                mic,
                worker,
                samples,
                control,
            }),
            bars: Vec::new(),
            levels,
        })
    }

    #[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
    pub fn start() -> Result<Self, String> {
        Err("Recording needs the full Quill build.".into())
    }

    /// Screenshot / fixture bar. Does not open a microphone.
    pub fn preview(path: PathBuf, seconds: i32, bars: Vec<u8>) -> Self {
        Self {
            recording: Recording::Ours(path),
            source: Source::Fixture {
                seconds: seconds.max(0),
                clock: RunClock::started_at(Instant::now()),
            },
            bars,
            levels: Arc::default(),
        }
    }

    /// The recording clock, while the microphone (or the fixture) is there.
    fn clock(&self) -> Option<&RunClock> {
        match &self.source {
            Source::Live(live) => Some(&live.clock),
            Source::Fixture { clock, .. } => Some(clock),
            Source::Closed => None,
        }
    }

    pub fn elapsed_secs(&self) -> i32 {
        if let Source::Fixture { seconds, .. } = self.source {
            return seconds;
        }
        self.clock()
            .map_or(Duration::ZERO, |clock| clock.elapsed_at(Instant::now()))
            .as_secs()
            .min(u64::from(i32::MAX as u32)) as i32
    }

    /// Stop listening but keep what was recorded. The microphone is
    /// released so the system indicator goes off; the file is made
    /// playable for a preview.
    pub fn pause(&mut self) {
        let now = Instant::now();
        match &mut self.source {
            Source::Live(live) => live.pause(now),
            Source::Fixture { clock, .. } => clock.pause_at(now),
            Source::Closed => {}
        }
    }

    /// Carry on recording after a [`Self::pause`].
    pub fn resume(&mut self) {
        let now = Instant::now();
        match &mut self.source {
            Source::Live(live) => live.resume(now),
            Source::Fixture { clock, .. } => clock.resume_at(now),
            Source::Closed => {}
        }
    }

    pub fn is_paused(&self) -> bool {
        self.clock().is_some_and(|clock| !clock.is_running())
    }

    /// The recording so far, once a pause has made the file playable.
    pub fn preview_path(&self) -> Option<&Path> {
        let ready = match &self.source {
            Source::Live(live) => live.preview_ready(),
            // A fixture has no encoder to wait for.
            Source::Fixture { clock, .. } => !clock.is_running(),
            Source::Closed => false,
        };
        match &self.recording {
            Recording::Ours(path) if ready => Some(path.as_path()),
            _ => None,
        }
    }

    /// The bars of the levels heard so far, read when the bar draws.
    pub fn live_bars(&self) -> Vec<u8> {
        if matches!(self.source, Source::Fixture { .. }) {
            return self.bars.clone();
        }
        match self.levels.lock() {
            Ok(levels) => collect_waveform(&levels, WAVEFORM_BAR_CAP),
            Err(_) => self.bars.clone(),
        }
    }

    /// The reason recording stopped on its own (device unplugged, no
    /// microphone access), if it did.
    #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
    pub fn failure(&self) -> Option<String> {
        use std::sync::atomic::Ordering;
        let Source::Live(live) = &self.source else {
            return None;
        };
        let error = live.mic.error.lock_or_recover().take();
        let error = error.or_else(|| live.control.ended.lock_or_recover().take());
        // The encoder only returns once the microphone is closed, so a
        // finished thread under a live capture panicked or failed.
        let error = error.or_else(|| {
            live.worker.is_finished().then(|| {
                crate::lang::tr(crate::lang::keys::Q_AV_THE_VOICE_ENCODER_STOPPED).to_string()
            })
        });
        error.or_else(|| {
            let idle = live.clock.elapsed_at(Instant::now()).as_secs() >= NO_AUDIO_SECS
                && live.samples.load(Ordering::Relaxed) == 0;
            idle.then(|| crate::media_tools::no_audio_message(false))
        })
    }

    #[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
    pub fn failure(&self) -> Option<String> {
        None
    }

    /// Close the microphone and remove the file. Joins the encoder, so the
    /// UI runs this off the UI thread.
    pub fn discard(mut self) {
        self.stop_live();
        let path = self.recording.hand_on();
        if let Some(path) = path
            && !self.is_fixture()
        {
            let _ = fs::remove_file(&path);
        }
    }

    fn is_fixture(&self) -> bool {
        matches!(self.source, Source::Fixture { .. })
    }

    /// Stop the encoder and keep the file when it holds audio. Joins the
    /// encoder here; the UI uses [`Self::close_microphone`] and finishes the
    /// rest off the UI thread.
    pub fn finish(self) -> Result<VoiceDraft, String> {
        self.close_microphone().complete()
    }

    /// Tell the microphone's thread to release it and hand back what is
    /// left: joining the encoder waits on that and on the disk, so
    /// [`VoiceFinish::complete`] runs off the UI thread.
    pub fn close_microphone(mut self) -> VoiceFinish {
        let wall = self
            .clock()
            .map_or(Duration::ZERO, |clock| clock.elapsed_at(Instant::now()));
        let worker = self.stop_mic();
        let ending = match (&self.source, worker) {
            (Source::Fixture { seconds, .. }, _) => Ending::Fixture(*seconds),
            (Source::Live(_) | Source::Closed, Some(worker)) => Ending::Encoder(worker),
            (Source::Live(_) | Source::Closed, None) => Ending::NoEncoder,
        };
        VoiceFinish {
            recording: self.recording.take(),
            ending,
            levels: self.levels.clone(),
            bars: std::mem::take(&mut self.bars),
            wall,
        }
    }

    /// Close the microphone; the encoder ends once the stream's sender
    /// drops.
    #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
    fn stop_mic(&mut self) -> Option<Worker> {
        match std::mem::replace(&mut self.source, Source::Closed) {
            Source::Live(live) => {
                drop(live.mic);
                Some(live.worker)
            }
            fixture @ Source::Fixture { .. } => {
                self.source = fixture;
                None
            }
            Source::Closed => None,
        }
    }

    #[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
    fn stop_mic(&mut self) -> Option<Worker> {
        if matches!(self.source, Source::Live(_)) {
            self.source = Source::Closed;
        }
        None
    }

    /// Close the microphone and join the encoder, dropping the result.
    fn stop_live(&mut self) {
        let _ = join_worker(self.stop_mic());
    }
}

/// The encoder thread of a finished capture.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
type Worker = std::thread::JoinHandle<Option<Result<u64, String>>>;
#[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
type Worker = ();

/// What the encoder reports: samples encoded, or why it failed.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
fn join_worker(worker: Option<Worker>) -> Option<Result<u64, String>> {
    let worker = worker?;
    Some(
        worker
            .join()
            .ok()
            .flatten()
            .unwrap_or_else(|| Err("The voice encoder crashed.".into())),
    )
}

#[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
fn join_worker(_worker: Option<Worker>) -> Option<Result<u64, String>> {
    None
}

/// Whose the recording's file is: ours to remove, or handed on (to the draft,
/// or removed already), after which no `Drop` touches it.
enum Recording {
    Ours(PathBuf),
    HandedOn,
}

impl Recording {
    /// The file, once: the caller owns it from here.
    fn hand_on(&mut self) -> Option<PathBuf> {
        match std::mem::replace(self, Self::HandedOn) {
            Self::Ours(path) => Some(path),
            Self::HandedOn => None,
        }
    }

    /// The whole value, leaving this one handed on.
    fn take(&mut self) -> Self {
        std::mem::replace(self, Self::HandedOn)
    }
}

/// A voice capture whose microphone is closed: everything needed to end
/// the file, and `Send`, so [`Self::complete`] can run on a background
/// thread.
pub struct VoiceFinish {
    recording: Recording,
    ending: Ending,
    levels: Arc<Mutex<Vec<u8>>>,
    bars: Vec<u8>,
    wall: Duration,
}

/// What ends a closed capture's file.
enum Ending {
    /// A screenshot fixture of this length: its file is kept whatever the
    /// encoder says.
    Fixture(i32),
    /// The microphone's encoder thread, to join.
    Encoder(Worker),
    /// There is no encoder to ask (no microphone build).
    NoEncoder,
}

impl VoiceFinish {
    /// Join the encoder and keep the file when it holds audio.
    pub fn complete(mut self) -> Result<VoiceDraft, String> {
        // The file is the draft's from here (or removed on an error).
        let Some(path) = self.recording.hand_on() else {
            return Err(crate::media_tools::no_audio_message(false));
        };
        let (fixture, samples) = match std::mem::replace(&mut self.ending, Ending::NoEncoder) {
            Ending::Fixture(seconds) => (Some(seconds), None),
            Ending::Encoder(worker) => (None, join_worker(Some(worker))),
            Ending::NoEncoder => (None, None),
        };
        let len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let encoded = match samples {
            Some(Err(ref reason)) => Err(reason.clone()),
            Some(Ok(0)) => Err(crate::media_tools::no_audio_message(false)),
            _ if fixture.is_some() => Ok(()),
            _ if len == 0 || !path.is_file() => Err(crate::media_tools::no_audio_message(false)),
            _ => Ok(()),
        };
        if let Err(reason) = encoded {
            if fixture.is_none() {
                let _ = fs::remove_file(&path);
            }
            return Err(reason);
        }
        // The encoded sample count is exact; the wall clock only stands in
        // for fixtures.
        let duration_secs = match (fixture, samples) {
            (Some(fixed), _) => fixed,
            (None, Some(Ok(total))) => (total as f64 / 48_000.0).round() as i32,
            _ => self.wall.as_secs_f64().round() as i32,
        }
        .max(1);
        let levels = self.levels.lock_or_recover().clone();
        let mut bars = collect_waveform(&levels, WAVEFORM_SAMPLES);
        if bars.is_empty() {
            bars = std::mem::take(&mut self.bars);
        }
        if bars.is_empty() {
            bars.push(8);
        }
        Ok(VoiceDraft {
            path,
            duration_secs,
            bars,
        })
    }
}

/// Closes the microphone of `source` and hands back the encoder to join.
#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
fn end_source(source: Source) -> Option<Worker> {
    match source {
        Source::Live(live) => {
            drop(live.mic);
            Some(live.worker)
        }
        Source::Fixture { .. } | Source::Closed => None,
    }
}

#[cfg(any(not(feature = "ui"), target_arch = "wasm32"))]
fn end_source(_source: Source) -> Option<Worker> {
    None
}

impl Drop for VoiceCapture {
    /// A capture dropped without `finish`, `close_microphone` or `discard`
    /// (the account switched, the composer went, Quill quit while
    /// recording) belongs to nobody: its file goes once the encoder ends,
    /// like a video note's. A fixture's file is kept, and one handed on
    /// (its path taken) is not ours. The microphone closes on the thread
    /// that ends the encoder, not here (closing a stream can stall).
    fn drop(&mut self) {
        if self.is_fixture() {
            return;
        }
        let path = self.recording.hand_on();
        let source = std::mem::replace(&mut self.source, Source::Closed);
        let Some(path) = path else {
            return;
        };
        if !matches!(source, Source::Live(_)) {
            let _ = fs::remove_file(&path);
            return;
        }
        // The encoder is still writing the file: close the microphone and
        // let it end first, off this thread (joining waits on the disk).
        let _ = crate::thread_guard::spawn_guarded("quill-voice-discard", move || {
            let _ = join_worker(end_source(source));
            let _ = fs::remove_file(&path);
        });
    }
}

impl Drop for VoiceFinish {
    /// A finish dropped before `complete` took its file (the window went,
    /// the account switched, Quill quit): the recording belongs to nobody,
    /// so its file goes once the encoder ends, as a capture's does. A
    /// fixture's file is kept, and a file `complete` handed on is not ours.
    fn drop(&mut self) {
        let Some(path) = self.recording.hand_on() else {
            return;
        };
        match std::mem::replace(&mut self.ending, Ending::NoEncoder) {
            Ending::Fixture(_) => {}
            Ending::NoEncoder => {
                let _ = fs::remove_file(&path);
            }
            Ending::Encoder(worker) => {
                // The encoder may still be writing: end it off this thread.
                let _ = crate::thread_guard::spawn_guarded("quill-voice-discard", move || {
                    let _ = join_worker(Some(worker));
                    let _ = fs::remove_file(&path);
                });
            }
        }
    }
}

/// A control in the recording bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordControl {
    /// Hands-free recording: Esc stops cancelling.
    Lock,
    /// Stop listening and keep what was said.
    Pause,
    /// Listen again after a pause.
    Resume,
    /// Play what was recorded so far (only while paused).
    Preview,
    /// "Play once": the recipient can listen a single time.
    PlayOnce,
    /// Throw the recording away.
    Discard,
    Send,
}

/// What the bar needs to know to choose its controls.
#[derive(Debug, Clone, Copy, Default)]
pub struct RecordBarFacts {
    /// A round video message (it cannot be paused).
    pub video: bool,
    pub paused: bool,
    /// Self-destructing messages exist only in private chats.
    pub once_allowed: bool,
}

/// The bar's controls, left to right. Tdesktop swaps the lock for a pause
/// button once locked and shows the play button on a paused recording;
/// Quill keeps the lock beside them and puts the one-time switch before
/// the delete button.
pub fn record_controls(facts: RecordBarFacts) -> Vec<RecordControl> {
    let mut controls = Vec::new();
    if facts.video {
        controls.push(RecordControl::Lock);
    } else if facts.paused {
        controls.push(RecordControl::Preview);
        controls.push(RecordControl::Resume);
    } else {
        controls.push(RecordControl::Lock);
        controls.push(RecordControl::Pause);
    }
    if facts.once_allowed {
        controls.push(RecordControl::PlayOnce);
    }
    controls.push(RecordControl::Discard);
    controls.push(RecordControl::Send);
    controls
}

impl RecordControl {
    /// Tooltip and accessible name (tdesktop `lng_record_*`).
    pub fn label(self, active: bool) -> &'static str {
        match self {
            RecordControl::Lock if active => "Unlock recording",
            RecordControl::Lock => "Lock recording",
            RecordControl::Pause => "Pause recording",
            RecordControl::Resume => "Resume recording",
            RecordControl::Preview if active => "Pause playback",
            RecordControl::Preview => "Play recording",
            RecordControl::PlayOnce if active => "The recipient will be able to listen only once.",
            RecordControl::PlayOnce => "Click to set this message to Play Once.",
            RecordControl::Discard => "Delete recording",
            RecordControl::Send => "Send recording",
        }
    }
}

/// True when `path` is an existing file (send-path check happens at the driver).
pub fn voice_file_ready(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_file(name: &str) -> PathBuf {
        let path = crate::scratch::unique_dir("quill-voice-drop").join(name);
        fs::write(&path, b"ogg").expect("write the file");
        path
    }

    #[test]
    fn a_capture_dropped_without_an_end_removes_its_file() {
        let path = scratch_file("lost.ogg");
        let capture = VoiceCapture {
            recording: Recording::Ours(path.clone()),
            source: Source::Closed,
            bars: Vec::new(),
            levels: Arc::default(),
        };
        drop(capture);
        assert!(!path.exists());
    }

    #[test]
    fn a_finish_dropped_before_complete_removes_its_file_and_a_fixture_keeps_it() {
        let path = scratch_file("unfinished.ogg");
        let finish = VoiceCapture {
            recording: Recording::Ours(path.clone()),
            source: Source::Closed,
            bars: Vec::new(),
            levels: Arc::default(),
        }
        .close_microphone();
        drop(finish);
        assert!(!path.exists(), "nobody took the file");
        let kept = scratch_file("fixture-finish.ogg");
        drop(VoiceCapture::preview(kept.clone(), 5, Vec::new()).close_microphone());
        assert!(kept.exists(), "a fixture's file is kept");
        // A finish that completes hands its file on: nothing is removed.
        let done = scratch_file("done.ogg");
        let draft = VoiceCapture::preview(done.clone(), 5, Vec::new())
            .close_microphone()
            .complete();
        assert!(draft.is_ok());
        assert!(done.exists());
    }

    #[test]
    fn a_fixture_capture_and_a_handed_on_file_are_kept() {
        let path = scratch_file("fixture.ogg");
        drop(VoiceCapture::preview(path.clone(), 5, Vec::new()));
        assert!(path.exists(), "a fixture's file is kept");
        let finished = VoiceCapture::preview(path.clone(), 5, Vec::new())
            .close_microphone()
            .complete();
        assert!(finished.is_ok());
        assert!(path.exists(), "a finished capture's file is the draft's");
    }

    #[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
    #[test]
    fn a_pause_inside_one_timeout_after_a_resume_is_still_flushed() {
        let control = Control::default();
        let (mut paused, mut flushes, mut resumes) = (false, 0, 0);
        let mut step = |control: &Control, paused: &mut bool| {
            control
                .follow_pause(paused, |s| {
                    match s {
                        PauseStep::Flush => flushes += 1,
                        PauseStep::Resume => resumes += 1,
                    }
                    Ok::<(), String>(())
                })
                .unwrap_or_default();
        };
        control.ask_pause();
        step(&control, &mut paused);
        assert_eq!(control.stage(), Handshake::Flushed);
        // Resume and pause again before the thread looks.
        control.ask_resume();
        control.ask_pause();
        assert_eq!(control.stage(), Handshake::PauseAsked);
        step(&control, &mut paused);
        assert_eq!(control.stage(), Handshake::Flushed);
        // A real resume still resumes.
        control.ask_resume();
        step(&control, &mut paused);
        assert_eq!(control.stage(), Handshake::Recording);
        assert_eq!((flushes, resumes), (1, 1));
    }

    #[test]
    fn waveform_5bit_roundtrip_matches_tdesktop_packing() {
        let samples = [31u8, 0, 1, 16, 7];
        let encoded = encode_waveform_5bit(&samples);
        let decoded = decode_waveform_5bit(&encoded);
        assert_eq!(&decoded[..samples.len()], &samples);
        assert_eq!(waveform_base64(&samples), STANDARD.encode(&encoded));
    }

    #[test]
    fn collected_waveform_scales_against_the_mean_like_tdesktop() {
        // 200 levels squeeze to 100 bars of the louder level of each pair.
        let levels: Vec<u8> = (0..200).map(|i| if i % 2 == 0 { 0 } else { 40 }).collect();
        let bars = collect_waveform(&levels, 100);
        assert_eq!(bars.len(), 100);
        // Every peak equals the mean, which is below the 1.8× ceiling.
        assert!(bars.iter().all(|&bar| bar == 17), "{bars:?}");
        // Silence stays flat (the 2500 floor), short recordings keep a bar each.
        assert_eq!(collect_waveform(&[0, 0, 0], 100), vec![0, 0, 0]);
        assert_eq!(collect_waveform(&[255], 100), vec![17]);
        assert!(collect_waveform(&[], 100).is_empty());
    }

    #[test]
    fn the_run_clock_skips_paused_time() {
        let t0 = Instant::now();
        let mut clock = RunClock::started_at(t0);
        assert_eq!(
            clock.elapsed_at(t0 + Duration::from_secs(3)),
            Duration::from_secs(3)
        );
        clock.pause_at(t0 + Duration::from_secs(3));
        assert!(!clock.is_running());
        assert_eq!(
            clock.elapsed_at(t0 + Duration::from_secs(60)),
            Duration::from_secs(3)
        );
        // Pausing twice changes nothing.
        clock.pause_at(t0 + Duration::from_secs(70));
        clock.resume_at(t0 + Duration::from_secs(100));
        assert!(clock.is_running());
        assert_eq!(
            clock.elapsed_at(t0 + Duration::from_secs(104)),
            Duration::from_secs(7)
        );
        // Resuming twice keeps the first instant.
        clock.resume_at(t0 + Duration::from_secs(102));
        assert_eq!(
            clock.elapsed_at(t0 + Duration::from_secs(104)),
            Duration::from_secs(7)
        );
    }

    #[test]
    fn the_bar_offers_pause_while_recording_and_resume_when_paused() {
        use RecordControl::*;
        let live = RecordBarFacts::default();
        assert_eq!(record_controls(live), vec![Lock, Pause, Discard, Send]);
        let paused = RecordBarFacts {
            paused: true,
            ..live
        };
        assert_eq!(
            record_controls(paused),
            vec![Preview, Resume, Discard, Send]
        );
        // Play once only where self-destructing messages exist.
        let private = RecordBarFacts {
            once_allowed: true,
            ..paused
        };
        assert_eq!(
            record_controls(private),
            vec![Preview, Resume, PlayOnce, Discard, Send]
        );
    }

    #[test]
    fn a_video_message_cannot_pause_or_preview() {
        use RecordControl::*;
        let video = RecordBarFacts {
            video: true,
            paused: true,
            once_allowed: false,
        };
        assert_eq!(record_controls(video), vec![Lock, Discard, Send]);
    }

    #[test]
    fn control_labels_follow_tdesktop() {
        assert_eq!(RecordControl::Pause.label(false), "Pause recording");
        assert_eq!(RecordControl::Resume.label(false), "Resume recording");
        assert_eq!(RecordControl::Preview.label(false), "Play recording");
        assert_eq!(RecordControl::Discard.label(false), "Delete recording");
        assert_eq!(
            RecordControl::PlayOnce.label(true),
            "The recipient will be able to listen only once."
        );
    }

    #[test]
    fn a_fixture_pauses_and_previews_without_a_microphone() {
        let path = PathBuf::from("/tmp/quill-fixture.ogg");
        let mut capture = VoiceCapture::preview(path.clone(), 4, vec![1, 2]);
        assert!(!capture.is_paused());
        assert_eq!(capture.preview_path(), None);
        capture.pause();
        assert!(capture.is_paused());
        assert_eq!(capture.preview_path(), Some(path.as_path()));
        capture.resume();
        assert!(!capture.is_paused());
        assert_eq!(capture.preview_path(), None);
    }

    #[test]
    fn duration_format_is_minutes_and_seconds() {
        assert_eq!(format_voice_duration(0), "0:00");
        assert_eq!(format_voice_duration(5), "0:05");
        assert_eq!(format_voice_duration(65), "1:05");
        assert_eq!(format_voice_duration(-3), "0:00");
    }
}
