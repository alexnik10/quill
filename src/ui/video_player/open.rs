//! Which backend a clip opens on.
#![deny(clippy::indexing_slicing)]

use super::{Backend, PlayerError, Purpose, backend_ffmpeg};
use std::path::Path;
use std::sync::Arc;

/// The backend for this file: a still first picture in screenshot
/// captures; on macOS AVPlayer, and FFmpeg for a video it can't decode
/// (`system_first`; FFmpeg alone with `QUILL_VIDEO_BACKEND=ffmpeg`); the
/// FFmpeg shim elsewhere.
pub(super) fn open_backend(path: &Path, purpose: Purpose) -> Result<Box<dyn Backend>, PlayerError> {
    #[cfg(test)]
    if let Some(backend) = super::tests::take_scripted_backend() {
        return Ok(backend);
    }
    // Only capture builds render a still (a blocking decode of up to two
    // seconds); the variable means nothing to other builds.
    // `QUILL_DEMO_REAL_PLAYER=1` keeps the real backend in a capture, for
    // playback and seek paths a still cannot exercise.
    #[cfg(feature = "demo-capture")]
    if std::env::var_os("QUILL_DEMO_CAPTURE").is_some()
        && std::env::var_os("QUILL_DEMO_REAL_PLAYER").is_none()
    {
        return super::backend_still::StillBackend::open(path)
            .map(|b| Box::new(b) as Box<dyn Backend>);
    }
    #[cfg(target_os = "macos")]
    if !backend_ffmpeg::preferred_on_macos() {
        let system = super::backend_avplayer::AvPlayerBackend::open(path)?;
        let path = path.to_path_buf();
        return Ok(system_first(system, purpose, move || {
            backend_ffmpeg::FfmpegBackend::open(&path, purpose)
        }));
    }
    backend_ffmpeg::FfmpegBackend::open(path, purpose).map(|b| Box::new(b) as Box<dyn Backend>)
}

pub(super) fn open_stream_backend(
    stream: Arc<quill::video_stream::StreamBuffer>,
    purpose: Purpose,
) -> Result<Box<dyn Backend>, PlayerError> {
    #[cfg(test)]
    if let Some(backend) = super::tests::take_scripted_backend() {
        return Ok(backend);
    }
    #[cfg(feature = "demo-capture")]
    if std::env::var_os("QUILL_DEMO_CAPTURE").is_some()
        && std::env::var_os("QUILL_DEMO_REAL_PLAYER").is_none()
    {
        return super::backend_still::StillBackend::open_stream(stream)
            .map(|b| Box::new(b) as Box<dyn Backend>);
    }
    #[cfg(target_os = "macos")]
    if !backend_ffmpeg::preferred_on_macos() {
        let system = super::backend_avplayer::AvPlayerBackend::open_stream(stream.clone())?;
        return Ok(system_first(system, purpose, move || {
            backend_ffmpeg::FfmpegBackend::open_stream(stream, purpose)
        }));
    }
    backend_ffmpeg::FfmpegBackend::open_stream(stream, purpose)
        .map(|b| Box::new(b) as Box<dyn Backend>)
}

#[cfg(target_os = "macos")]
fn system_first(
    system: super::backend_avplayer::AvPlayerBackend,
    purpose: Purpose,
    decoder: impl FnOnce() -> Result<backend_ffmpeg::FfmpegBackend, PlayerError> + 'static,
) -> Box<dyn Backend> {
    Box::new(super::system_first::SystemFirst::new(
        Box::new(system),
        Box::new(move |size| {
            decodes_for(purpose, size)
                .then(decoder)
                .and_then(Result::ok)
                .map(|backend| Box::new(backend) as Box<dyn Backend>)
        }),
    ))
}

/// Whether FFmpeg takes over a video of this size: software decoding leaves
/// inline clips above 1080p to the viewer, as on Linux and Windows.
#[cfg(any(target_os = "macos", test))]
pub(super) fn decodes_for(purpose: Purpose, size: Option<(u32, u32)>) -> bool {
    let Purpose::Inline { .. } = purpose else {
        return true;
    };
    let side = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
    size.is_none_or(|(width, height)| {
        crate::ui::inline_video::within_inline_area(side(width), side(height))
    })
}

/// Whether every clip is decoded in software into BGRA images in this
/// process (FFmpeg): inline tiles then decode at their own size, leave
/// clips above 1080p still and share a memory budget. AVPlayer decodes in
/// hardware into buffers of its own; the few clips it hands over say so
/// themselves ([`super::VideoPlayer::fell_back`]).
pub(crate) fn decodes_in_process() -> bool {
    cfg!(not(target_os = "macos")) || backend_ffmpeg::preferred_on_macos()
}

/// Whether a `.gif` file can play through the player: only through FFmpeg
/// (AVPlayer does not read GIF).
pub(crate) fn plays_gif_files() -> bool {
    if cfg!(target_os = "macos") {
        return backend_ffmpeg::preferred_on_macos();
    }
    gif_player_from(quill::video_decode::available_now())
}

/// Only a finished load: a GIF opened while the shim still loads plays in
/// process, which every GIF can, instead of failing later in a player
/// whose shim turns out to be missing.
pub(super) fn gif_player_from(loaded: Option<bool>) -> bool {
    loaded == Some(true)
}
