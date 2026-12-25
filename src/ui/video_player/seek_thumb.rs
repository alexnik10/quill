//! Dedicated background worker that extracts seek-preview thumbnail frames for
//! one open viewer video without touching main playback.
//!
//! - **macOS (default):** `AVAssetImageGenerator` on the worker thread with
//!   `appliesPreferredTrackTransform = true`, hardware downscaling via
//!   `maximumSize`, fast keyframe tolerance on clips `> 30 s`, and ColorSync
//!   HDR10/HLG/P3 → sRGB conversion via `image_decode::draw_srgb`. Progressive
//!   streams use a strict read-only `AVAssetResourceLoaderDelegate` backed by
//!   `StreamBuffer::read_local_only` (zero TDLib downloads). A file whose
//!   video macOS can't decode goes to the FFmpeg decoder below.
//! - **Linux & Windows (and macOS `QUILL_VIDEO_BACKEND=ffmpeg`):**
//!   `quill::video_decode::ThumbnailDecoder` (software, 1 thread, no audio,
//!   fast `qv_seek_keyframe`, SAR/display-matrix rotation, PQ/HLG tone map,
//!   and local-only `AVIOContext` for streams).
//! - **`wasm32`:** Compile-time no-op stub returning `None` (scrubber shows the
//!   timestamp pill only).
#![deny(clippy::indexing_slicing)]

use futures_channel::oneshot;
use gpui_kit::RenderImage;
use quill::ids::RequestId;
use quill::locks::lock_or_recover;
use quill::video_stream::StreamBuffer;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

enum DeliveryQueue {
    /// Both sender and receiver are alive.
    Open {
        items: VecDeque<ThumbDelivery>,
        wake: Option<oneshot::Sender<()>>,
    },
    /// Sender dropped with queued items still unread; receiver drains them
    /// before reporting end-of-stream (`None`).
    SenderClosed { items: VecDeque<ThumbDelivery> },
    /// Receiver dropped, or all queued items were drained after sender drop.
    Closed,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ThumbSender(Arc<Mutex<DeliveryQueue>>);

#[cfg(not(target_arch = "wasm32"))]
impl ThumbSender {
    fn send(&self, delivery: ThumbDelivery) -> bool {
        let notify = {
            let mut q = lock_or_recover(&self.0);
            let DeliveryQueue::Open { items, wake } = &mut *q else {
                return false;
            };
            items.push_back(delivery);
            wake.take()
        };
        if let Some(tx) = notify {
            let _ = tx.send(());
        }
        true
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for ThumbSender {
    fn drop(&mut self) {
        let notify = {
            let mut q = lock_or_recover(&self.0);
            let prev = std::mem::replace(&mut *q, DeliveryQueue::Closed);
            match prev {
                DeliveryQueue::Open { items, wake } => {
                    if !items.is_empty() {
                        *q = DeliveryQueue::SenderClosed { items };
                    }
                    wake
                }
                DeliveryQueue::SenderClosed { items } => {
                    if !items.is_empty() {
                        *q = DeliveryQueue::SenderClosed { items };
                    }
                    None
                }
                DeliveryQueue::Closed => None,
            }
        };
        if let Some(tx) = notify {
            let _ = tx.send(());
        }
    }
}

/// Async receiver for decoded seek thumbnails backed solely by
/// `futures_channel::oneshot` (works identically on macOS, Linux, Windows,
/// and `wasm32` without extra stream crates).
pub(crate) struct ThumbReceiver(Arc<Mutex<DeliveryQueue>>);

impl ThumbReceiver {
    pub(crate) async fn next(&mut self) -> Option<ThumbDelivery> {
        loop {
            let rx = {
                let mut q = lock_or_recover(&self.0);
                match &mut *q {
                    DeliveryQueue::Open { items, wake } => {
                        if let Some(item) = items.pop_front() {
                            return Some(item);
                        }
                        let (tx, rx) = oneshot::channel();
                        *wake = Some(tx);
                        rx
                    }
                    DeliveryQueue::SenderClosed { items } => {
                        if let Some(item) = items.pop_front() {
                            if items.is_empty() {
                                *q = DeliveryQueue::Closed;
                            }
                            return Some(item);
                        }
                        *q = DeliveryQueue::Closed;
                        return None;
                    }
                    DeliveryQueue::Closed => return None,
                }
            };
            // Always loop back and re-inspect `DeliveryQueue` so any items
            // queued right before the sender dropped are drained before `None`.
            let _ = rx.await;
        }
    }
}

impl Drop for ThumbReceiver {
    fn drop(&mut self) {
        let mut q = lock_or_recover(&self.0);
        *q = DeliveryQueue::Closed;
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn thumb_channel() -> (ThumbSender, ThumbReceiver) {
    let shared = Arc::new(Mutex::new(DeliveryQueue::Open {
        items: VecDeque::new(),
        wake: None,
    }));
    (ThumbSender(shared.clone()), ThumbReceiver(shared))
}

/// Media source for thumbnail extraction.
#[derive(Clone)]
pub(crate) enum SeekThumbSource {
    LocalFile(PathBuf),
    Stream(Arc<StreamBuffer>),
}

/// One thumbnail decode request (latest-request-wins coalescing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThumbRequest {
    pub(crate) request: RequestId,
    pub(crate) bucket_ms: u64,
    pub(crate) duration_secs: f64,
    pub(crate) max_px: (u32, u32),
    pub(crate) turns: u8,
}

/// Outcome of decoding a requested timestamp.
pub(crate) enum ThumbOutcome {
    Frame(Arc<RenderImage>),
    /// Requested timestamp is not yet locally buffered (retryable later).
    Unbuffered,
    /// Single timestamp failed on a clip that already produced frames; keep
    /// previews alive for other timestamps.
    Missed,
    /// Clip cannot produce thumbnails (audio-only, unsupported, or missing decoder).
    Unavailable,
}

/// Message sent from the worker thread back to the viewer's scoped task.
pub(crate) struct ThumbDelivery {
    pub(crate) request: RequestId,
    pub(crate) bucket_ms: u64,
    pub(crate) turns: u8,
    pub(crate) outcome: ThumbOutcome,
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{
        SeekThumbSource, ThumbDelivery, ThumbOutcome, ThumbReceiver, ThumbRequest, ThumbSender,
        thumb_channel,
    };
    use crate::ui::video_player::{backend_ffmpeg, rotate};
    use gpui_kit::RenderImage;
    use quill::locks::lock_or_recover;
    use quill::media_viewer::seek_preview::prefer_keyframe_seek;
    use quill::video_decode::{ThumbDecodeError, ThumbnailDecoder};
    use std::path::PathBuf;
    use std::sync::{Arc, Condvar, Mutex};

    /// Whether a decoder/generator has produced at least one valid frame for
    /// the current clip.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum DecoderHealth {
        Unproven,
        Proven,
    }

    /// Map a post-rotation display pixel box back to pre-turn decode pixels so
    /// 90° / 270° user rotations decode at full sharpness before turning.
    pub(super) fn pre_turn_max_px(max_px: (u32, u32), turns: u8) -> (u32, u32) {
        if turns % 2 == 1 {
            (max_px.1, max_px.0)
        } else {
            max_px
        }
    }

    /// Downgrade a single-timestamp failure to `Missed` once the clip has
    /// already produced a valid frame.
    pub(super) fn classify_outcome(
        health: &mut DecoderHealth,
        outcome: ThumbOutcome,
    ) -> ThumbOutcome {
        match outcome {
            ThumbOutcome::Frame(image) => {
                *health = DecoderHealth::Proven;
                ThumbOutcome::Frame(image)
            }
            ThumbOutcome::Unavailable => match *health {
                DecoderHealth::Proven => ThumbOutcome::Missed,
                DecoderHealth::Unproven => ThumbOutcome::Unavailable,
            },
            other => other,
        }
    }

    enum WorkerInbox {
        Open { latest: Option<ThumbRequest> },
        Closed,
    }

    struct WorkerShared {
        slot: Mutex<WorkerInbox>,
        cvar: Condvar,
    }

    /// Handle to the dedicated background thumbnail extractor thread.
    /// Dropping it signals shutdown and wakes the thread so it exits promptly.
    pub(crate) struct SeekThumbWorker {
        shared: Arc<WorkerShared>,
    }

    impl SeekThumbWorker {
        /// Spawn a dedicated worker for `source`. Returns `None` if no native
        /// thumbnail decoder can run on this system.
        pub(crate) fn spawn(source: SeekThumbSource) -> Option<(Self, ThumbReceiver)> {
            if !supported_here() {
                return None;
            }
            let (tx, rx) = thumb_channel();
            let shared = Arc::new(WorkerShared {
                slot: Mutex::new(WorkerInbox::Open { latest: None }),
                cvar: Condvar::new(),
            });
            let worker_shared = shared.clone();
            quill::thread_guard::spawn_guarded("quill-seek-thumb", move || {
                run_worker(source, worker_shared, tx);
            })
            .ok()?;
            Some((Self { shared }, rx))
        }

        /// Overwrite any pending request with `req` (latest-request-wins).
        pub(crate) fn request(&self, req: ThumbRequest) {
            let mut slot = lock_or_recover(&self.shared.slot);
            if let WorkerInbox::Open { latest } = &mut *slot {
                *latest = Some(req);
                self.shared.cvar.notify_one();
            }
        }

        /// Inert handle that spawns no OS thread, for cross-platform unit tests.
        #[cfg(test)]
        pub(crate) fn inert() -> Self {
            Self {
                shared: Arc::new(WorkerShared {
                    slot: Mutex::new(WorkerInbox::Closed),
                    cvar: Condvar::new(),
                }),
            }
        }
    }

    impl Drop for SeekThumbWorker {
        fn drop(&mut self) {
            let mut slot = lock_or_recover(&self.shared.slot);
            *slot = WorkerInbox::Closed;
            self.shared.cvar.notify_all();
        }
    }

    pub(crate) fn supported_here() -> bool {
        #[cfg(target_os = "macos")]
        {
            true
        }
        #[cfg(not(target_os = "macos"))]
        {
            quill::video_decode::available_now() == Some(true)
        }
    }

    fn run_worker(source: SeekThumbSource, shared: Arc<WorkerShared>, tx: ThumbSender) {
        let mut decoder = BackendDecoder::new(source);
        loop {
            let req = {
                let mut slot = lock_or_recover(&shared.slot);
                loop {
                    match &mut *slot {
                        WorkerInbox::Closed => return,
                        WorkerInbox::Open { latest } => {
                            if let Some(req) = latest.take() {
                                break req;
                            }
                            slot = match shared.cvar.wait(slot) {
                                Ok(guard) => guard,
                                Err(poisoned) => poisoned.into_inner(),
                            };
                        }
                    }
                }
            };
            let outcome = decoder.decode(req);
            let fatal = matches!(outcome, ThumbOutcome::Unavailable);
            if !tx.send(ThumbDelivery {
                request: req.request,
                bucket_ms: req.bucket_ms,
                turns: req.turns,
                outcome,
            }) || fatal
            {
                return;
            }
        }
    }

    /// Synchronous single-frame decode for deterministic screenshot captures
    /// (`QUILL_DEMO_CAPTURE`).
    #[cfg(feature = "demo-capture")]
    pub(crate) fn decode_still_sync(source: &SeekThumbSource, req: ThumbRequest) -> ThumbOutcome {
        let mut decoder = BackendDecoder::new(source.clone());
        decoder.decode(req)
    }

    fn apply_turns(image: Arc<RenderImage>, turns: u8) -> Arc<RenderImage> {
        let turns = turns % 4;
        if turns == 0 {
            return image;
        }
        rotate::turn_render_image(&image, turns, false).unwrap_or(image)
    }

    pub(super) struct BackendDecoder {
        source: SeekThumbSource,
        health: DecoderHealth,
        ffmpeg: Option<(FfmpegSourceKey, ThumbnailDecoder)>,
        #[cfg(target_os = "macos")]
        macos: SystemThumbs,
    }

    /// Where the system's generator stands for this source.
    #[cfg(target_os = "macos")]
    enum SystemThumbs {
        /// None made, or the last one dropped before it showed a frame.
        Closed,
        Open(macos::MacThumbGenerator),
        /// macOS can't decode this video: FFmpeg has it from now on.
        Refused,
    }

    #[derive(Clone, PartialEq, Eq)]
    enum FfmpegSourceKey {
        Local(PathBuf, (u32, u32)),
        Stream((u32, u32)),
    }

    impl BackendDecoder {
        pub(super) fn new(source: SeekThumbSource) -> Self {
            Self {
                source,
                health: DecoderHealth::Unproven,
                ffmpeg: None,
                #[cfg(target_os = "macos")]
                macos: SystemThumbs::Closed,
            }
        }

        pub(super) fn decode(&mut self, req: ThumbRequest) -> ThumbOutcome {
            let raw = self.decode_raw(req);
            classify_outcome(&mut self.health, raw)
        }

        fn decode_raw(&mut self, req: ThumbRequest) -> ThumbOutcome {
            let secs = (req.bucket_ms as f64 / 1000.0).max(0.0);
            // Pre-flight streaming check: never touch decoder if unbuffered.
            if let SeekThumbSource::Stream(stream) = &self.source
                && !stream.is_time_buffered(secs, req.duration_secs)
            {
                return ThumbOutcome::Unbuffered;
            }
            #[cfg(target_os = "macos")]
            if !backend_ffmpeg::preferred_on_macos() && !matches!(self.macos, SystemThumbs::Refused)
            {
                match self.decode_macos(secs, req) {
                    ThumbOutcome::Frame(image) => return ThumbOutcome::Frame(image),
                    ThumbOutcome::Unbuffered => return ThumbOutcome::Unbuffered,
                    ThumbOutcome::Missed => return ThumbOutcome::Missed,
                    ThumbOutcome::Unavailable => {
                        // Fall through to FFmpeg if installed (e.g., WebM/VP9).
                        if !quill::video_decode::available() {
                            return ThumbOutcome::Unavailable;
                        }
                    }
                }
            }
            self.decode_ffmpeg(secs, req)
        }

        #[cfg(target_os = "macos")]
        fn decode_macos(&mut self, secs: f64, req: ThumbRequest) -> ThumbOutcome {
            // Upgrade streaming source to local file once download finishes.
            let local_path = match &self.source {
                SeekThumbSource::LocalFile(path) => Some(path.clone()),
                SeekThumbSource::Stream(stream) => {
                    stream.is_completed().then(|| stream.local_path()).flatten()
                }
            };
            if let Some(path) = local_path {
                let kept = matches!(
                    &self.macos,
                    SystemThumbs::Open(generator) if generator.matches_local(&path)
                );
                if !kept {
                    self.macos = macos::MacThumbGenerator::open_local(&path)
                        .map_or(SystemThumbs::Closed, SystemThumbs::Open);
                }
            } else if let SeekThumbSource::Stream(stream) = &self.source
                && matches!(self.macos, SystemThumbs::Closed)
            {
                self.macos = macos::MacThumbGenerator::open_stream(stream.clone())
                    .map_or(SystemThumbs::Closed, SystemThumbs::Open);
            }
            let SystemThumbs::Open(generator) = &mut self.macos else {
                return match &self.source {
                    SeekThumbSource::Stream(stream) if !stream.is_completed() => {
                        ThumbOutcome::Unbuffered
                    }
                    _ => ThumbOutcome::Unavailable,
                };
            };
            let decode_max_px = pre_turn_max_px(req.max_px, req.turns);
            let outcome = generator.frame_at(secs, req.duration_secs, decode_max_px);
            let proven = generator.is_proven();
            if !proven && !matches!(outcome, ThumbOutcome::Frame(_)) && generator.cannot_decode() {
                self.macos = SystemThumbs::Refused;
                return ThumbOutcome::Unavailable;
            }
            match outcome {
                ThumbOutcome::Frame(image) => ThumbOutcome::Frame(apply_turns(image, req.turns)),
                ThumbOutcome::Unavailable if proven => ThumbOutcome::Missed,
                other => {
                    if !proven {
                        // Drop an unproven generator on failure so the next
                        // hover creates a fresh AVURLAsset once the MP4 header
                        // arrives instead of staying poisoned until completion.
                        self.macos = SystemThumbs::Closed;
                    }
                    other
                }
            }
        }

        fn decode_ffmpeg(&mut self, secs: f64, req: ThumbRequest) -> ThumbOutcome {
            let (max_w, max_h) = pre_turn_max_px(req.max_px, req.turns);
            let completed_path: Option<PathBuf> = match &self.source {
                SeekThumbSource::LocalFile(path) => Some(path.clone()),
                SeekThumbSource::Stream(stream) => {
                    stream.is_completed().then(|| stream.local_path()).flatten()
                }
            };
            let desired_key = match &completed_path {
                Some(path) => FfmpegSourceKey::Local(path.clone(), (max_w, max_h)),
                None => FfmpegSourceKey::Stream((max_w, max_h)),
            };
            let need_open = self
                .ffmpeg
                .as_ref()
                .is_none_or(|(key, _)| *key != desired_key);
            if need_open {
                self.ffmpeg = None;
                let opened = match (&completed_path, &self.source) {
                    (Some(path), _) => ThumbnailDecoder::open(path, max_w, max_h),
                    (None, SeekThumbSource::Stream(stream)) => {
                        ThumbnailDecoder::open_stream_local_only(stream.clone(), max_w, max_h)
                    }
                    (None, SeekThumbSource::LocalFile(path)) => {
                        ThumbnailDecoder::open(path, max_w, max_h)
                    }
                };
                match opened {
                    Ok(dec) => self.ffmpeg = Some((desired_key, dec)),
                    Err(ThumbDecodeError::Unbuffered) => return ThumbOutcome::Unbuffered,
                    Err(ThumbDecodeError::Failed(_)) => {
                        return match &self.source {
                            SeekThumbSource::Stream(stream) if !stream.is_completed() => {
                                ThumbOutcome::Unbuffered
                            }
                            _ => ThumbOutcome::Unavailable,
                        };
                    }
                }
            }
            let Some((_, dec)) = self.ffmpeg.as_mut() else {
                return ThumbOutcome::Unavailable;
            };
            let keyframe_only = prefer_keyframe_seek(req.duration_secs);
            match dec.frame_at(secs, keyframe_only) {
                Ok(frame) => match backend_ffmpeg::render_image(frame, dec.bgra_pool()) {
                    Some(image) => ThumbOutcome::Frame(apply_turns(image, req.turns)),
                    None => ThumbOutcome::Unavailable,
                },
                Err(ThumbDecodeError::Unbuffered) => ThumbOutcome::Unbuffered,
                Err(ThumbDecodeError::Failed(_)) => match &self.source {
                    SeekThumbSource::Stream(stream) if !stream.is_completed() => {
                        // Drop the demuxer so the next buffered hover reopens cleanly.
                        self.ffmpeg = None;
                        ThumbOutcome::Unbuffered
                    }
                    _ => ThumbOutcome::Unavailable,
                },
            }
        }
    }

    #[cfg(target_os = "macos")]
    mod macos {
        use super::{DecoderHealth, ThumbOutcome};
        use dispatch2::{DispatchQueue, DispatchRetained};
        use gpui_kit::RenderImage;
        use objc2::rc::{Retained, autoreleasepool};
        use objc2::runtime::ProtocolObject;
        use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
        use objc2_av_foundation::{
            AVAssetImageGenerator, AVAssetResourceLoader, AVAssetResourceLoaderDelegate,
            AVAssetResourceLoadingRequest, AVURLAsset,
        };
        use objc2_core_foundation::CGSize;
        use objc2_core_media::{CMTime, kCMTimePositiveInfinity};
        use objc2_foundation::{NSData, NSError, NSObject, NSObjectProtocol, NSString, NSURL};
        use quill::locks::lock_or_recover;
        use quill::media_viewer::seek_preview::prefer_keyframe_seek;
        use quill::video_stream::{LocalStreamRead, StreamBuffer};
        use std::fs::File;
        use std::path::{Path, PathBuf};
        use std::sync::{Arc, Mutex};

        const TIMESCALE: i32 = 600;
        const MAX_CHUNK_BYTES: usize = 256 * 1024;

        struct ReadOnlyLoaderState {
            stream: Arc<StreamBuffer>,
            cached_file: Option<(PathBuf, File)>,
            saw_unbuffered: bool,
        }

        fn uti_for_mime(mime: &str) -> &'static str {
            if mime.eq_ignore_ascii_case("video/quicktime") {
                "com.apple.quicktime-movie"
            } else if mime.eq_ignore_ascii_case("video/webm") {
                "org.webmproject.webm"
            } else {
                "public.mpeg-4"
            }
        }

        fn fulfill_local_only(
            state: &mut ReadOnlyLoaderState,
            request: &AVAssetResourceLoadingRequest,
        ) {
            // SAFETY: `request` is a live AVAssetResourceLoadingRequest on our serial loader queue.
            unsafe {
                if request.isCancelled() || request.isFinished() {
                    return;
                }
                if let Some(info) = request.contentInformationRequest() {
                    let uti = NSString::from_str(uti_for_mime(state.stream.mime_type()));
                    info.setContentType(Some(&uti));
                    info.setContentLength(
                        i64::try_from(state.stream.total_size()).unwrap_or(i64::MAX),
                    );
                    info.setByteRangeAccessSupported(true);
                }
                let Some(data_req) = request.dataRequest() else {
                    request.finishLoading();
                    return;
                };
                let total = state.stream.total_size();
                let req_offset = u64::try_from(data_req.requestedOffset()).unwrap_or(0);
                let req_len = u64::try_from(data_req.requestedLength()).unwrap_or(0);
                let end = if data_req.requestsAllDataToEndOfResource() {
                    total
                } else {
                    req_offset.saturating_add(req_len).min(total)
                };
                let start_cursor = u64::try_from(data_req.currentOffset()).unwrap_or(req_offset);
                let mut cursor = start_cursor;
                let open_ended = data_req.requestsAllDataToEndOfResource();
                let mut buf = vec![0u8; MAX_CHUNK_BYTES];
                while cursor < end {
                    let want = usize::try_from(end.saturating_sub(cursor))
                        .unwrap_or(MAX_CHUNK_BYTES)
                        .min(MAX_CHUNK_BYTES);
                    let Some(dst) = buf.get_mut(..want) else {
                        break;
                    };
                    match state
                        .stream
                        .read_local_only(cursor, dst, &mut state.cached_file)
                    {
                        LocalStreamRead::Data(n) => {
                            if let Some(bytes) = buf.get(..n) {
                                let data = NSData::with_bytes(bytes);
                                data_req.respondWithData(&data);
                            }
                            cursor = cursor.saturating_add(n as u64);
                        }
                        LocalStreamRead::Eof => {
                            request.finishLoading();
                            return;
                        }
                        LocalStreamRead::Unbuffered => {
                            state.saw_unbuffered = true;
                            if open_ended && cursor > start_cursor {
                                // Delivered all locally buffered bytes for an
                                // open-ended read; finish cleanly so AVFoundation
                                // can parse headers/frames already received.
                                request.finishLoading();
                            } else {
                                let err = NSError::errorWithDomain_code_userInfo(
                                    &NSString::from_str("QuillSeekThumbUnbuffered"),
                                    -1009,
                                    None,
                                );
                                request.finishLoadingWithError(Some(&err));
                            }
                            return;
                        }
                        LocalStreamRead::Closed => {
                            let err = NSError::errorWithDomain_code_userInfo(
                                &NSString::from_str("QuillSeekThumbClosed"),
                                -1,
                                None,
                            );
                            request.finishLoadingWithError(Some(&err));
                            return;
                        }
                    }
                }
                request.finishLoading();
            }
        }

        define_class!(
            #[unsafe(super(NSObject))]
            #[name = "QuillReadOnlyThumbLoaderDelegate"]
            #[ivars = Arc<Mutex<ReadOnlyLoaderState>>]
            struct ReadOnlyThumbLoaderDelegate;

            unsafe impl NSObjectProtocol for ReadOnlyThumbLoaderDelegate {}

            unsafe impl AVAssetResourceLoaderDelegate for ReadOnlyThumbLoaderDelegate {
                #[unsafe(method(resourceLoader:shouldWaitForLoadingOfRequestedResource:))]
                fn should_wait_for_loading(
                    &self,
                    _resource_loader: &AVAssetResourceLoader,
                    loading_request: &AVAssetResourceLoadingRequest,
                ) -> bool {
                    quill::thread_guard::ffi_boundary(false, || {
                        let mut state = lock_or_recover(self.ivars());
                        fulfill_local_only(&mut state, loading_request);
                        true
                    })
                }
            }
        );

        struct StreamAttachment {
            _delegate: Retained<ReadOnlyThumbLoaderDelegate>,
            _queue: DispatchRetained<DispatchQueue>,
            state: Arc<Mutex<ReadOnlyLoaderState>>,
        }

        pub(super) struct MacThumbGenerator {
            local_path: Option<PathBuf>,
            _asset: Retained<AVURLAsset>,
            generator: Retained<AVAssetImageGenerator>,
            stream: Option<StreamAttachment>,
            health: DecoderHealth,
        }

        impl MacThumbGenerator {
            pub(super) fn matches_local(&self, path: &Path) -> bool {
                self.local_path.as_deref() == Some(path)
            }

            pub(super) fn is_proven(&self) -> bool {
                matches!(self.health, DecoderHealth::Proven)
            }

            /// Whether macOS has no decoder for this file's video. `false`
            /// while a stream has not shown its tracks.
            pub(super) fn cannot_decode(&self) -> bool {
                autoreleasepool(|_| {
                    crate::ui::video_player::system_video::undecodable_video(&self._asset).is_some()
                })
            }

            pub(super) fn open_local(path: &Path) -> Option<Self> {
                let path_str = path.to_str()?;
                autoreleasepool(|_| {
                    // SAFETY: AVURLAsset and AVAssetImageGenerator are thread-safe to
                    // create and use on a dedicated background worker thread.
                    unsafe {
                        let url = NSURL::fileURLWithPath(&NSString::from_str(path_str));
                        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
                        let generator = AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset);
                        generator.setAppliesPreferredTrackTransform(true);
                        Some(Self {
                            local_path: Some(path.to_path_buf()),
                            _asset: asset,
                            generator,
                            stream: None,
                            health: DecoderHealth::Unproven,
                        })
                    }
                })
            }

            pub(super) fn open_stream(stream: Arc<StreamBuffer>) -> Option<Self> {
                autoreleasepool(|_| {
                    let ext = if stream.mime_type().eq_ignore_ascii_case("video/quicktime") {
                        "mov"
                    } else {
                        "mp4"
                    };
                    let url_str = format!("quill-thumb-stream://file/{}.{ext}", stream.file_id().0);
                    let url = NSURL::URLWithString(&NSString::from_str(&url_str))?;
                    let state = Arc::new(Mutex::new(ReadOnlyLoaderState {
                        stream,
                        cached_file: None,
                        saw_unbuffered: false,
                    }));
                    let queue = DispatchQueue::new("org.shinycake.quill.seek-thumb", None);
                    // SAFETY: valid URL, delegate, and serial dispatch queue outliving
                    // the asset inside `StreamAttachment`.
                    unsafe {
                        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
                        let this = ReadOnlyThumbLoaderDelegate::alloc().set_ivars(state.clone());
                        let delegate: Retained<ReadOnlyThumbLoaderDelegate> =
                            msg_send![super(this), init];
                        asset.resourceLoader().setDelegate_queue(
                            Some(ProtocolObject::from_ref(&*delegate)),
                            Some(&queue),
                        );
                        let generator = AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset);
                        generator.setAppliesPreferredTrackTransform(true);
                        Some(Self {
                            local_path: None,
                            _asset: asset,
                            generator,
                            stream: Some(StreamAttachment {
                                _delegate: delegate,
                                _queue: queue,
                                state,
                            }),
                            health: DecoderHealth::Unproven,
                        })
                    }
                })
            }

            pub(super) fn frame_at(
                &mut self,
                secs: f64,
                duration_secs: f64,
                max_px: (u32, u32),
            ) -> ThumbOutcome {
                if let Some(attachment) = &self.stream {
                    lock_or_recover(&attachment.state).saw_unbuffered = false;
                }
                let cg_image = autoreleasepool(|_| {
                    // SAFETY: `self.generator` is owned exclusively by this worker thread;
                    // `actual_time` is nullable per Apple documentation.
                    #[allow(deprecated)]
                    unsafe {
                        let max_size = CGSize::new(f64::from(max_px.0), f64::from(max_px.1));
                        let _: () = msg_send![&*self.generator, setMaximumSize: max_size];
                        if prefer_keyframe_seek(duration_secs) {
                            self.generator
                                .setRequestedTimeToleranceBefore(kCMTimePositiveInfinity);
                            self.generator
                                .setRequestedTimeToleranceAfter(CMTime::with_seconds(
                                    0.0, TIMESCALE,
                                ));
                        } else {
                            let tol = CMTime::with_seconds(0.15, TIMESCALE);
                            self.generator.setRequestedTimeToleranceBefore(tol);
                            self.generator.setRequestedTimeToleranceAfter(tol);
                        }
                        let time = CMTime::with_seconds(secs.max(0.0), TIMESCALE);
                        self.generator
                            .copyCGImageAtTime_actualTime_error(time, std::ptr::null_mut())
                            .ok()
                    }
                });
                let Some(cg_image) = cg_image else {
                    if let Some(attachment) = &self.stream {
                        let st = lock_or_recover(&attachment.state);
                        if st.saw_unbuffered || !st.stream.is_completed() {
                            return ThumbOutcome::Unbuffered;
                        }
                    }
                    return ThumbOutcome::Unavailable;
                };
                let Ok(mut rgba) = crate::ui::image_decode::draw_srgb(&cg_image) else {
                    return ThumbOutcome::Unavailable;
                };
                // GPUI RenderImage holds BGRA.
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                let image =
                    RenderImage::new(smallvec::SmallVec::from_buf([image::Frame::new(rgba)]));
                self.health = DecoderHealth::Proven;
                ThumbOutcome::Frame(Arc::new(image))
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::{SeekThumbSource, ThumbOutcome, ThumbReceiver, ThumbRequest};

    pub(crate) struct SeekThumbWorker;

    impl SeekThumbWorker {
        pub(crate) fn spawn(_source: SeekThumbSource) -> Option<(Self, ThumbReceiver)> {
            None
        }

        pub(crate) fn request(&self, _req: ThumbRequest) {}

        #[cfg(test)]
        pub(crate) fn inert() -> Self {
            Self
        }
    }

    #[cfg(feature = "demo-capture")]
    pub(crate) fn decode_still_sync(_source: &SeekThumbSource, _req: ThumbRequest) -> ThumbOutcome {
        ThumbOutcome::Unavailable
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::SeekThumbWorker;
#[cfg(all(not(target_arch = "wasm32"), feature = "demo-capture"))]
pub(crate) use native::decode_still_sync;

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::SeekThumbWorker;
#[cfg(all(target_arch = "wasm32", feature = "demo-capture"))]
pub(crate) use wasm::decode_still_sync;

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
#[path = "seek_thumb_tests.rs"]
mod tests;
