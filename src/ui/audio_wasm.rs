//! Wasm32 no-op stub for in-process desktop audio (`rodio` / `cpal` / `ogg`).

use std::fmt;
use std::path::Path;

use quill::connect::SoundResolution;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum EngineView {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Failed,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct Simulation {
    pub(in crate::ui) fail: bool,
    pub(in crate::ui) stall: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AudioError {
    Open,
    Unsupported,
    NoOutput,
    DeviceStalled,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::Open => f.write_str("couldn't open the audio file"),
            AudioError::Unsupported => f.write_str("this audio format can't be played"),
            AudioError::NoOutput => f.write_str("no audio output device"),
            AudioError::DeviceStalled => f.write_str("the audio device isn't responding"),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct SharedOutput;

impl SharedOutput {
    pub(super) fn new() -> Self {
        Self
    }

    pub(super) fn set_on_ready(&self, _wake: fn()) {}

    pub(super) fn keep_open_idle(&self) {}
}

pub(in crate::ui) struct AudioEngine;

impl AudioEngine {
    pub(in crate::ui) fn new(_output: SharedOutput) -> Self {
        Self
    }

    pub(in crate::ui) fn set_simulation(&mut self, _simulation: Option<Simulation>) {}

    pub(in crate::ui) fn set_sim_time(
        &mut self,
        _now: impl Fn() -> quill::clock::Instant + 'static,
    ) {
    }

    pub(in crate::ui) fn set_on_built(&mut self, _wake: fn()) {}

    pub(in crate::ui) fn error(&self) -> Option<AudioError> {
        None
    }

    /// Nothing is loaded in the browser, so no file is held.
    pub(in crate::ui) fn held_path(&self) -> Option<&Path> {
        None
    }

    pub(in crate::ui) fn state(&self) -> EngineView {
        EngineView::Idle
    }

    pub(in crate::ui) fn position_secs(&self) -> f64 {
        0.0
    }

    pub(in crate::ui) fn seek_pending(&self) -> bool {
        false
    }

    pub(in crate::ui) fn settle(&mut self) {}

    pub(in crate::ui) fn take_start_failed(&mut self) -> bool {
        false
    }

    pub(in crate::ui) fn start(
        &mut self,
        _path: &Path,
        _offset_secs: f64,
        _volume: f32,
        _speed: f64,
        _duration_secs: f64,
    ) -> Result<(), AudioError> {
        Err(AudioError::NoOutput)
    }

    pub(in crate::ui) fn is_loaded(&self) -> bool {
        false
    }

    pub(in crate::ui) fn is_ended(&self) -> bool {
        false
    }

    pub(in crate::ui) fn pause(&mut self) {}

    pub(in crate::ui) fn resume(&mut self, _offset_secs: f64) -> Result<(), AudioError> {
        Err(AudioError::NoOutput)
    }

    pub(in crate::ui) fn seek(
        &mut self,
        _offset_secs: f64,
        _playing: bool,
    ) -> Result<(), AudioError> {
        Err(AudioError::NoOutput)
    }

    pub(in crate::ui) fn set_volume(&mut self, _volume: f32) {}

    pub(in crate::ui) fn set_speed(&mut self, _speed: f64) {}

    pub(in crate::ui) fn stop(&mut self) {}
}

pub(in crate::ui) fn video_output_ready() -> bool {
    false
}

pub(super) fn share_output_with_video(_output: &SharedOutput) {}

pub(super) struct StreamSound;

impl StreamSound {
    pub(super) fn start(
        _tap: quill::video_decode::AudioTap,
        _volume: f32,
        _speed: f64,
        _playing: bool,
    ) -> Option<Self> {
        None
    }

    pub(super) fn play(&self) {}

    pub(super) fn pause(&self) {}

    pub(super) fn lost(&self) -> bool {
        true
    }

    pub(super) fn set_volume(&self, _volume: f32) {}

    pub(super) fn set_speed(&self, _speed: f64) {}

    pub(super) fn flush(&self) {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NotificationSound {
    DefaultTone,
    File(std::path::PathBuf),
}

pub(super) fn notification_sound(
    _resolution: Option<SoundResolution>,
) -> Option<NotificationSound> {
    None
}

pub(super) struct NotificationSounds;

impl NotificationSounds {
    pub(super) fn new(_output: SharedOutput) -> Self {
        Self
    }

    pub(super) fn play(&mut self, _sound: NotificationSound) {}

    pub(super) fn play_at(&mut self, _sound: NotificationSound, _volume_percent: Option<u8>) {}
}
