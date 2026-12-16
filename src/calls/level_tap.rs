//! A microphone level tap: a microphone opened through Quill's capture
//! path (`calls::capture`, cpal), measured in tgcalls' windows
//! (`calls::audio_level`), with the latest level readable from anywhere.
//!
//! During a call the call's own capture stream feeds the level
//! (`connect::call_audio`), so no second device open happens. The tap
//! opens the device by itself for the Settings > Calls microphone test,
//! and for a group call whose own capture is not running. CoreAudio, WASAPI (shared
//! mode) and PulseAudio / PipeWire share a capture device between
//! clients; a raw ALSA `hw:` device may refuse, in which case the tap
//! reports an error.

#[cfg(not(target_arch = "wasm32"))]
use crate::calls::capture::mic_cpal::{CpalMic, MicHealth};
#[cfg(not(target_arch = "wasm32"))]
use crate::calls::capture::{
    AudioFrame, CaptureError, FrameSink, LevelCell, MicCapture, MicControls,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::cpal_stream::MicThread;
use crate::locks::LockExt;
#[cfg(not(target_arch = "wasm32"))]
use std::convert::Infallible;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::Mutex;

/// Where level readers get their values from. The driver's call audio
/// takes a boxed source so tests can feed levels without a microphone.
pub trait LevelSource {
    /// The highest level measured since the previous call, then reset;
    /// `None` when no window completed since.
    fn take_level(&self) -> Option<f32>;
    /// The error that stopped the source, if any.
    fn error(&self) -> Option<String>;
}

/// An open microphone measured for levels, on its own thread. Dropping it
/// closes the device there.
#[cfg(not(target_arch = "wasm32"))]
pub struct LevelTap {
    _device: MicThread<Infallible>,
    controls: Arc<MicControls>,
    health: MicHealth,
}

#[cfg(target_arch = "wasm32")]
pub struct LevelTap;

#[cfg(target_arch = "wasm32")]
impl LevelTap {
    pub fn open_default() -> Result<Self, String> {
        Err("Microphone input is unavailable in the web demo.".into())
    }
}

#[cfg(target_arch = "wasm32")]
impl LevelSource for LevelTap {
    fn take_level(&self) -> Option<f32> {
        None
    }

    fn error(&self) -> Option<String> {
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl LevelTap {
    /// Open the default input device and start measuring the raw input,
    /// without noise suppression, as tdesktop's `AudioInputTester` does.
    /// Waits for the device, so call it off the UI thread.
    pub fn open_default() -> Result<Self, String> {
        let controls = Arc::new(MicControls::new(false, Arc::new(LevelCell::default())));
        let mut mic = CpalMic::new(controls.clone());
        let health = mic.health();
        let device = MicThread::open(
            "quill-level-tap",
            move || {
                let sink: FrameSink<AudioFrame> = FrameSink::new(1);
                mic.start(None, sink.clone())
                    .map_err(|err: CaptureError| err.to_string())?;
                Ok((mic, sink))
            },
            |_, never: Infallible| match never {},
        )?;
        Ok(Self {
            _device: device,
            controls,
            health,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl LevelSource for LevelTap {
    fn take_level(&self) -> Option<f32> {
        self.controls.level().take()
    }

    fn error(&self) -> Option<String> {
        self.health.error()
    }
}

/// A fixed level, for screenshot demos and tests.
pub struct FixedLevel(pub Mutex<f32>);

impl LevelSource for FixedLevel {
    fn take_level(&self) -> Option<f32> {
        Some(*self.0.lock_or_recover())
    }

    fn error(&self) -> Option<String> {
        None
    }
}
