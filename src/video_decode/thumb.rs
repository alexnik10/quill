//! Dedicated lightweight single-frame video thumbnail decoder over the
//! runtime-loaded `quillvideo` FFmpeg shim.
//!
//! Designed for hover/drag seek previews: software-only, 1 thread, no audio,
//! scaled to the preview box, rotated upright, with fast keyframe seeking on
//! long clips and pure local-only streaming I/O so hovering unbuffered ranges
//! never stalls playback or issues TDLib downloads.
#![deny(clippy::indexing_slicing)]

use super::ffi::FfiDemuxer;
use super::{BgraPool, Demuxer, Item, MediaInfo, OpenOptions, PixelOutput, VideoFrame};
use crate::video_stream::StreamBuffer;
use std::path::Path;
use std::sync::Arc;

/// Why decoding a single preview frame did not produce an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbDecodeError {
    /// Progressive stream did not have the needed byte ranges locally yet.
    Unbuffered,
    /// Open or decode error (unsupported codec, audio-only, corrupt file).
    Failed(String),
}

/// Reusable video-only decoder for seek preview thumbnails. Owned by a single
/// background worker thread; dropping it closes the FFmpeg context immediately.
pub struct ThumbnailDecoder {
    demuxer: FfiDemuxer,
    pool: BgraPool,
}

impl ThumbnailDecoder {
    fn options(max_width: u32, max_height: u32) -> OpenOptions {
        OpenOptions {
            max_width: max_width.max(16),
            max_height: max_height.max(16),
            threads: 1,
            want_audio: false,
            video_frames: 1,
            output: PixelOutput::Bgra,
            // Software decode at thumbnail resolution avoids GPU session
            // contention with main playback.
            hardware: false,
        }
    }

    /// Open a completed local file for thumbnail extraction.
    pub fn open(path: &Path, max_width: u32, max_height: u32) -> Result<Self, ThumbDecodeError> {
        let pool = BgraPool::default();
        let demuxer = FfiDemuxer::open(path, &Self::options(max_width, max_height))
            .map_err(ThumbDecodeError::Failed)?
            .with_bgra_pool(pool.clone());
        if !demuxer.info().has_video {
            return Err(ThumbDecodeError::Failed("no video stream".into()));
        }
        Ok(Self { demuxer, pool })
    }

    /// Open a progressive [`StreamBuffer`] in strict local-only mode (never
    /// blocks, never triggers TDLib downloads).
    pub fn open_stream_local_only(
        stream: Arc<StreamBuffer>,
        max_width: u32,
        max_height: u32,
    ) -> Result<Self, ThumbDecodeError> {
        let pool = BgraPool::default();
        let demuxer =
            FfiDemuxer::open_stream_local_only(stream, &Self::options(max_width, max_height))
                .map_err(|err| {
                    // Opening can fail because header/moov bytes are not local yet.
                    ThumbDecodeError::Failed(err)
                })?
                .with_bgra_pool(pool.clone());
        if !demuxer.info().has_video {
            return Err(ThumbDecodeError::Failed("no video stream".into()));
        }
        Ok(Self { demuxer, pool })
    }

    pub fn info(&self) -> MediaInfo {
        self.demuxer.info()
    }

    pub fn bgra_pool(&self) -> &BgraPool {
        &self.pool
    }

    /// Seek to `secs` and decode one upright BGRA frame.
    ///
    /// When `keyframe_only` is `true`, uses `qv_seek_keyframe` so only a single
    /// I-frame is decoded (no GOP scan). When `false` (short clips), performs an
    /// accurate seek.
    pub fn frame_at(
        &mut self,
        secs: f64,
        keyframe_only: bool,
    ) -> Result<VideoFrame, ThumbDecodeError> {
        let target = if secs.is_finite() { secs.max(0.0) } else { 0.0 };
        self.demuxer.clear_unbuffered_flag();
        let seek_res = if keyframe_only {
            self.demuxer.seek_keyframe(target)
        } else {
            self.demuxer.seek(target)
        };
        if let Err(err) = seek_res {
            return Err(if self.demuxer.saw_unbuffered() {
                ThumbDecodeError::Unbuffered
            } else {
                ThumbDecodeError::Failed(err)
            });
        }
        loop {
            match self.demuxer.next() {
                Ok(Some(Item::Video(frame))) => return Ok(frame),
                Ok(Some(Item::Audio(_))) => continue,
                Ok(None) => {
                    return Err(if self.demuxer.saw_unbuffered() {
                        ThumbDecodeError::Unbuffered
                    } else {
                        ThumbDecodeError::Failed("no frame at target timestamp".into())
                    });
                }
                Err(err) => {
                    return Err(if self.demuxer.saw_unbuffered() {
                        ThumbDecodeError::Unbuffered
                    } else {
                        ThumbDecodeError::Failed(err)
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn rotated_clip_decodes_upright_thumbnail_when_shim_is_available() {
        if !crate::video_decode::available() {
            return;
        }
        let mut decoder = ThumbnailDecoder::open(&fixture("clip-rotated.mp4"), 160, 140)
            .expect("open rotated fixture");
        let info = decoder.info();
        assert!(info.has_video);
        let frame = decoder.frame_at(0.2, false).expect("decode rotated frame");
        assert_eq!((frame.width, frame.height), (info.width, info.height));
        assert!(frame.width <= 160 && frame.height <= 140);
        // Rotated fixture is portrait once turned upright.
        assert!(
            frame.height > frame.width,
            "expected upright portrait frame, got {}x{}",
            frame.width,
            frame.height
        );
    }

    #[test]
    fn keyframe_seek_decodes_h264_and_vp9_thumbnails_when_shim_is_available() {
        if !crate::video_decode::available() {
            return;
        }
        for name in ["clip-h264-aac.mp4", "clip-vp9.webm"] {
            let mut decoder =
                ThumbnailDecoder::open(&fixture(name), 160, 140).expect("open fixture");
            let frame = decoder.frame_at(0.5, true).expect("decode keyframe");
            assert!(frame.width > 0 && frame.height > 0);
            assert!(frame.width <= 160 && frame.height <= 140);
        }
    }
}
