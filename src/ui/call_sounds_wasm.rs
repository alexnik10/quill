//! Wasm32 no-op stub for desktop call ringtones and sound cues.

use super::app::QuillApp;
use super::audio::SharedOutput;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CallSound {
    Incoming,
    Ringback,
    Connect,
    End,
    BusyTone,
    Mute,
    Unmute,
}

pub(super) struct CallSounds;

impl CallSounds {
    pub(super) fn new(_output: SharedOutput) -> Self {
        Self
    }

    pub(super) fn set_enabled(&mut self, _enabled: bool) {}

    pub(super) fn play(&mut self, _sound: CallSound) {}

    pub(super) fn play_cue(&mut self, _sound: CallSound) {}

    pub(super) fn looping(&self) -> Option<CallSound> {
        None
    }

    pub(super) fn keep_looping(&mut self, _sound: Option<CallSound>) {}
}

#[derive(Default)]
pub(super) struct SoundMarks;

impl SoundMarks {
    pub(super) fn connected_call(_call_id: i32) -> Self {
        Self
    }
}

impl QuillApp {
    pub(super) fn sync_call_sounds(&mut self) {}
}
