//! Wasm32 no-op stub for the runtime-loaded `quillvideo` FFmpeg shim.

use super::nv12::PixelOutput;
use super::{AudioChunk, BgraPool, Demuxer, Item, MediaInfo, OpenOptions};
use std::path::Path;

pub(super) fn library_name() -> &'static str {
    "quillvideo"
}

pub(super) fn loaded() -> Option<bool> {
    Some(false)
}

pub(super) fn availability() -> Result<(), &'static str> {
    Err("Video playback is unavailable in the web demo")
}

pub(super) struct FfiDemuxer;

impl FfiDemuxer {
    pub(super) fn open(_path: &Path, _options: &OpenOptions) -> Result<Self, String> {
        Err("Video playback is unavailable in the web demo".into())
    }

    pub(super) fn open_stream(
        _stream: std::sync::Arc<crate::video_stream::StreamBuffer>,
        _options: &OpenOptions,
    ) -> Result<Self, String> {
        Err("Video playback is unavailable in the web demo".into())
    }

    pub(super) fn open_stream_local_only(
        _stream: std::sync::Arc<crate::video_stream::StreamBuffer>,
        _options: &OpenOptions,
    ) -> Result<Self, String> {
        Err("Video playback is unavailable in the web demo".into())
    }

    pub(super) fn with_bgra_pool(self, _pool: BgraPool) -> Self {
        self
    }

    pub(super) fn seek_keyframe(&mut self, _secs: f64) -> Result<(), String> {
        Err("Video playback is unavailable in the web demo".into())
    }

    pub(super) fn set_hdr_tonemap(&mut self, _enable: bool) {}

    pub(super) fn clear_unbuffered_flag(&mut self) {}

    pub(super) fn saw_unbuffered(&self) -> bool {
        false
    }
}

impl Demuxer for FfiDemuxer {
    fn info(&self) -> MediaInfo {
        MediaInfo::default()
    }

    fn next(&mut self) -> Result<Option<Item>, String> {
        Ok(None)
    }

    fn next_sound(&mut self) -> Result<Option<AudioChunk>, String> {
        Ok(None)
    }

    fn seek(&mut self, _secs: f64) -> Result<(), String> {
        Err("Video playback is unavailable in the web demo".into())
    }

    fn set_output(&mut self, _output: PixelOutput) {}
}
