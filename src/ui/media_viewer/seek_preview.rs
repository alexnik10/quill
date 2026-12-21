//! Explicit state machine and `QuillApp` wiring for the media viewer's live
//! video seek preview thumbnail.
//!
//! Owned by `VideoControlsState` (per viewer window, per account). Replacing or
//! dropping [`SeekPreview`] via `VideoControlsState::clear_clip` deterministically
//! shuts down the background worker thread, cancels the scoped delivery task,
//! and retires every cached [`OwnedImage`] from GPUI's GPU sprite atlas.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use crate::ui::owned_image::OwnedImage;
use crate::ui::video_player::seek_thumb::{
    SeekThumbSource, SeekThumbWorker, ThumbDelivery, ThumbOutcome, ThumbRequest,
};
use gpui_kit::{Context, RenderImage, Task};
use quill::clock::Instant;
use quill::ids::FileId;
use quill::media_viewer::MediaViewerItem;
use quill::media_viewer::seek_preview::{PreviewBox, bucket_ms, fit_preview_box};
use std::collections::HashMap;
use std::sync::Arc;

/// Maximum decoded thumbnails retained per open video. At 2× Retina worst case
/// (`320 × 280 × 4` ≈ 358 KB, typical 16:9 `320 × 180 × 4` ≈ 230 KB), 32
/// frames stay under ~7–11 MB and are retired immediately on clip change.
const THUMB_CACHE_CAP: usize = 32;

/// Render-only snapshot handed to `VideoController` / `VideoScrubber`.
#[derive(Clone)]
pub(crate) struct SeekPreviewDraw {
    pub(crate) image: Option<Arc<RenderImage>>,
    pub(crate) box_size: PreviewBox,
}

/// Identifies the clip file and user rotation a [`SeekPreviewSession`] belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreviewSourceKey {
    pub(crate) file_id: Option<FileId>,
    pub(crate) turns: u8,
}

/// Bounded LRU cache that owns every decoded thumbnail as an [`OwnedImage`],
/// ensuring evicted and dropped frames are retired from GPUI's GPU atlas.
pub(crate) struct ThumbCache {
    cap: usize,
    tick: u64,
    entries: HashMap<u64, (u64, OwnedImage)>,
}

impl ThumbCache {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub(crate) fn get(&mut self, bucket_ms: u64) -> Option<Arc<RenderImage>> {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        self.entries.get_mut(&bucket_ms).map(|(used, owned)| {
            *used = tick;
            (**owned).clone()
        })
    }

    pub(crate) fn peek(&self, bucket_ms: u64) -> Option<Arc<RenderImage>> {
        self.entries
            .get(&bucket_ms)
            .map(|(_, owned)| (**owned).clone())
    }

    pub(crate) fn insert(&mut self, bucket_ms: u64, image: OwnedImage) {
        self.tick = self.tick.saturating_add(1);
        self.entries.insert(bucket_ms, (self.tick, image));
        if self.entries.len() <= self.cap {
            return;
        }
        if let Some(oldest_key) = self
            .entries
            .iter()
            .min_by_key(|(_, (used, _))| *used)
            .map(|(k, _)| *k)
        {
            // Dropping the evicted `OwnedImage` retires it from the GPU atlas.
            let _ = self.entries.remove(&oldest_key);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Which pointer interaction currently drives the seek preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewInteraction {
    Hover,
    Scrub,
}

/// Interactive stage of an active seek preview session.
#[derive(Default)]
pub(crate) enum PreviewStage {
    /// Pointer is neither hovering nor dragging the scrubber.
    #[default]
    Hidden,
    /// Cached frame matches `bucket_ms`.
    Ready {
        _interaction: PreviewInteraction,
        _target_ms: u64,
        bucket_ms: u64,
    },
    /// Waiting for `bucket_ms` to decode; `previous_bucket` stays visible to
    /// prevent flicker during scrubbing.
    Decoding {
        _interaction: PreviewInteraction,
        _target_ms: u64,
        bucket_ms: u64,
        previous_bucket: Option<u64>,
        _requested_at: Instant,
    },
    /// Hovered/scrubbed position lies in an unbuffered region of a progressive
    /// stream; the scrubber renders only the `0:05` timestamp pill.
    Unbuffered {
        _interaction: PreviewInteraction,
        _target_ms: u64,
    },
}

/// Live seek-preview session for one open video clip.
pub(crate) struct SeekPreviewSession {
    source: PreviewSourceKey,
    cache: ThumbCache,
    worker: SeekThumbWorker,
    stage: PreviewStage,
    _receiver: Task<()>,
}

/// Per-clip seek preview state owned by `VideoControlsState`.
#[derive(Default)]
pub(crate) enum SeekPreview {
    /// No active preview session (closed, GIF/loop, or not hovered yet).
    #[default]
    Inactive,
    /// Active extractor and bounded LRU cache for the current clip.
    Active(SeekPreviewSession),
    /// Clip cannot produce thumbnails (audio-only, unsupported, or `wasm32`).
    Unavailable,
}

/// Decision returned by [`SeekPreviewSession::seek_to`] so tests and callers
/// can observe whether a background decode was needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewAction {
    /// Satisfied from cache or unchanged bucket; no decode dispatched.
    NoDecode,
    /// Dispatched a decode request for this millisecond bucket.
    Decode(u64),
}

impl SeekPreviewSession {
    fn new(source: PreviewSourceKey, worker: SeekThumbWorker, receiver: Task<()>) -> Self {
        Self {
            source,
            cache: ThumbCache::new(THUMB_CACHE_CAP),
            worker,
            stage: PreviewStage::Hidden,
            _receiver: receiver,
        }
    }

    pub(crate) fn source(&self) -> &PreviewSourceKey {
        &self.source
    }

    pub(crate) fn hide(&mut self) {
        self.stage = PreviewStage::Hidden;
    }

    pub(crate) fn invalidate_turns(&mut self, turns: u8) {
        let turns = turns % 4;
        if self.source.turns == turns {
            return;
        }
        self.source.turns = turns;
        self.cache.clear();
        self.stage = PreviewStage::Hidden;
    }

    /// Move the preview target to `target_ms` / `bucket`. Returns whether the
    /// worker must decode `bucket`.
    pub(crate) fn transition_to(
        &mut self,
        interaction: PreviewInteraction,
        target_ms: u64,
        bucket: u64,
        buffered: bool,
        now: Instant,
    ) -> PreviewAction {
        if !buffered {
            self.stage = PreviewStage::Unbuffered {
                _interaction: interaction,
                _target_ms: target_ms,
            };
            return PreviewAction::NoDecode;
        }
        if self.cache.get(bucket).is_some() {
            self.stage = PreviewStage::Ready {
                _interaction: interaction,
                _target_ms: target_ms,
                bucket_ms: bucket,
            };
            return PreviewAction::NoDecode;
        }
        // Already decoding this exact bucket: just update metadata.
        if let PreviewStage::Decoding {
            _interaction: cur_interaction,
            _target_ms: cur_target,
            bucket_ms,
            ..
        } = &mut self.stage
            && *bucket_ms == bucket
        {
            *cur_interaction = interaction;
            *cur_target = target_ms;
            return PreviewAction::NoDecode;
        }
        let previous_bucket = match &self.stage {
            PreviewStage::Ready { bucket_ms, .. } => Some(*bucket_ms),
            PreviewStage::Decoding {
                previous_bucket, ..
            } => *previous_bucket,
            PreviewStage::Hidden | PreviewStage::Unbuffered { .. } => None,
        };
        self.stage = PreviewStage::Decoding {
            _interaction: interaction,
            _target_ms: target_ms,
            bucket_ms: bucket,
            previous_bucket,
            _requested_at: now,
        };
        PreviewAction::Decode(bucket)
    }

    /// Apply a completed worker delivery. Returns `Ok(changed)` or `Err(())`
    /// when the clip permanently cannot produce thumbnails (`Unavailable`).
    pub(crate) fn apply_delivery(&mut self, delivery: ThumbDelivery) -> Result<bool, ()> {
        if delivery.turns % 4 != self.source.turns {
            // Stale frame from an older user rotation: discard cleanly.
            return Ok(false);
        }
        match delivery.outcome {
            ThumbOutcome::Unavailable => Err(()),
            ThumbOutcome::Unbuffered => {
                if let PreviewStage::Decoding {
                    _interaction,
                    _target_ms,
                    bucket_ms,
                    ..
                } = self.stage
                    && bucket_ms == delivery.bucket_ms
                {
                    self.stage = PreviewStage::Unbuffered {
                        _interaction,
                        _target_ms,
                    };
                    return Ok(true);
                }
                Ok(false)
            }
            ThumbOutcome::Frame(image) => {
                self.cache
                    .insert(delivery.bucket_ms, OwnedImage::new(image));
                match &mut self.stage {
                    PreviewStage::Decoding {
                        _interaction,
                        _target_ms,
                        bucket_ms,
                        previous_bucket,
                        ..
                    } => {
                        if *bucket_ms == delivery.bucket_ms {
                            self.stage = PreviewStage::Ready {
                                _interaction: *_interaction,
                                _target_ms: *_target_ms,
                                bucket_ms: delivery.bucket_ms,
                            };
                            Ok(true)
                        } else {
                            // Superseded by a newer scrub target: show this
                            // freshly decoded frame as the holdover until the
                            // newer target arrives.
                            *previous_bucket = Some(delivery.bucket_ms);
                            Ok(true)
                        }
                    }
                    // Never clobber a settled `Ready` or `Hidden` stage with a
                    // late out-of-order frame (it stays cached for later hits).
                    PreviewStage::Hidden
                    | PreviewStage::Ready { .. }
                    | PreviewStage::Unbuffered { .. } => Ok(false),
                }
            }
        }
    }

    /// Current frame to draw in the scrubber popup, if any.
    pub(crate) fn shown_image(&self) -> Option<Arc<RenderImage>> {
        match &self.stage {
            PreviewStage::Ready { bucket_ms, .. } => self.cache.peek(*bucket_ms),
            PreviewStage::Decoding {
                previous_bucket: Some(prev),
                ..
            } => self.cache.peek(*prev),
            PreviewStage::Hidden
            | PreviewStage::Decoding {
                previous_bucket: None,
                ..
            }
            | PreviewStage::Unbuffered { .. } => None,
        }
    }
}

impl SeekPreview {
    pub(crate) fn hide(&mut self) {
        if let Self::Active(session) = self {
            session.hide();
        }
    }

    pub(crate) fn invalidate_for_rotation(&mut self, turns: u8) {
        if let Self::Active(session) = self {
            session.invalidate_turns(turns);
        }
    }

    pub(crate) fn draw_snapshot(&self, box_size: PreviewBox) -> Option<SeekPreviewDraw> {
        let Self::Active(session) = self else {
            return None;
        };
        let image = session.shown_image()?;
        Some(SeekPreviewDraw {
            image: Some(image),
            box_size,
        })
    }
}

impl QuillApp {
    /// Resolve the preview source for the currently open viewer video.
    fn viewer_seek_thumb_source(&self, item: &MediaViewerItem) -> Option<SeekThumbSource> {
        if item.loops() {
            return None;
        }
        if let Some(path) = self.viewer_clip_path(item) {
            return Some(SeekThumbSource::LocalFile(path));
        }
        self.viewer
            .clip
            .stream()
            .map(|stream| SeekThumbSource::Stream(stream.buffer.clone()))
    }

    fn viewer_preview_source_key(&self, item: &MediaViewerItem) -> PreviewSourceKey {
        PreviewSourceKey {
            file_id: item.play_file_id,
            turns: self.viewer.reorient.orientation().turns % 4,
        }
    }

    /// Hide the seek preview popup while keeping the warm worker & LRU cache
    /// alive for the open clip.
    pub(in crate::ui) fn hide_viewer_seek_preview(&mut self) {
        self.viewer.controls.seek_preview.hide();
    }

    /// Update the live seek preview target on scrubber hover or drag.
    pub(in crate::ui) fn update_viewer_seek_preview(
        &mut self,
        interaction: PreviewInteraction,
        target_secs: f64,
        duration_secs: f64,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        if !target_secs.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
            self.hide_viewer_seek_preview();
            return;
        }
        let Some(item) = self.viewer.state.current().cloned() else {
            return;
        };
        if item.kind != quill::media_viewer::MediaViewerKind::Video || item.loops() {
            return;
        }
        let source_key = self.viewer_preview_source_key(&item);
        // Reset if the clip file changed since last hover (e.g. quality switch).
        if let SeekPreview::Active(session) = &self.viewer.controls.seek_preview
            && session.source().file_id != source_key.file_id
        {
            self.viewer.controls.seek_preview = SeekPreview::Inactive;
        }
        if matches!(self.viewer.controls.seek_preview, SeekPreview::Unavailable) {
            return;
        }
        let Some(source) = self.viewer_seek_thumb_source(&item) else {
            return;
        };
        let target_clamped = target_secs.clamp(0.0, duration_secs);
        let target_ms = (target_clamped * 1000.0).round().max(0.0) as u64;
        let bucket = bucket_ms(target_clamped, duration_secs);
        let buffered = match &source {
            SeekThumbSource::LocalFile(_) => true,
            SeekThumbSource::Stream(stream) => {
                stream.is_time_buffered(bucket as f64 / 1000.0, duration_secs)
            }
        };
        let box_size = fit_preview_box(item.natural_size, source_key.turns);
        let max_px = box_size.decode_pixels(scale_factor);
        let now = cx.background_executor().now();

        // Lazily spawn the worker on first hover/scrub.
        if matches!(self.viewer.controls.seek_preview, SeekPreview::Inactive) {
            let Some((worker, mut rx)) = SeekThumbWorker::spawn(source.clone()) else {
                self.viewer.controls.seek_preview = SeekPreview::Unavailable;
                return;
            };
            let receiver = self.spawn_scoped(cx, async move |this, cx| {
                while let Some(delivery) = rx.next().await {
                    let keep_going = this
                        .update(cx, |this, cx| {
                            this.on_viewer_seek_thumb_delivery(delivery, cx)
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            });
            self.viewer.controls.seek_preview = SeekPreview::Active(SeekPreviewSession::new(
                source_key.clone(),
                worker,
                receiver,
            ));
        }

        if let SeekPreview::Active(session) = &mut self.viewer.controls.seek_preview {
            session.invalidate_turns(source_key.turns);
            let action = session.transition_to(interaction, target_ms, bucket, buffered, now);
            if let PreviewAction::Decode(req_bucket) = action {
                let req = ThumbRequest {
                    bucket_ms: req_bucket,
                    duration_secs,
                    max_px,
                    turns: source_key.turns,
                };
                #[cfg(feature = "demo-capture")]
                if std::env::var_os("QUILL_DEMO_CAPTURE").is_some()
                    && std::env::var_os("QUILL_DEMO_REAL_PLAYER").is_none()
                {
                    let outcome =
                        crate::ui::video_player::seek_thumb::decode_still_sync(&source, req);
                    let delivery = ThumbDelivery {
                        bucket_ms: req_bucket,
                        turns: source_key.turns,
                        outcome,
                    };
                    let _ = self.on_viewer_seek_thumb_delivery(delivery, cx);
                    return;
                }
                session.worker.request(req);
            }
        }
    }

    /// Receive a decoded thumbnail from the background worker on the UI thread.
    /// Returns `true` while the receiver task should keep listening.
    fn on_viewer_seek_thumb_delivery(
        &mut self,
        delivery: ThumbDelivery,
        cx: &mut Context<Self>,
    ) -> bool {
        let SeekPreview::Active(session) = &mut self.viewer.controls.seek_preview else {
            return false;
        };
        match session.apply_delivery(delivery) {
            Ok(changed) => {
                if changed {
                    self.notify_viewer_panel(cx);
                }
                true
            }
            Err(()) => {
                self.viewer.controls.seek_preview = SeekPreview::Unavailable;
                self.notify_viewer_panel(cx);
                false
            }
        }
    }

    /// Ensure demo setups that set `viewer.controls.hover` directly (without a
    /// mouse move event) trigger the seek preview before rendering.
    pub(super) fn sync_viewer_seek_preview_on_render(
        &mut self,
        total: f64,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        if self.viewer.visibility.is_hidden() {
            return;
        }
        if let Some(secs) = self.viewer.controls.seek_preview() {
            if matches!(self.viewer.controls.seek_preview, SeekPreview::Inactive) {
                self.update_viewer_seek_preview(
                    PreviewInteraction::Scrub,
                    secs,
                    total,
                    scale_factor,
                    cx,
                );
            }
        } else if let Some(frac) = self.viewer.controls.hover
            && matches!(self.viewer.controls.seek_preview, SeekPreview::Inactive)
        {
            self.update_viewer_seek_preview(
                PreviewInteraction::Hover,
                f64::from(frac.clamp(0.0, 1.0)) * total,
                total,
                scale_factor,
                cx,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::image_budget::{begin_frame, take_unshowable};
    use smallvec::SmallVec;

    fn test_image() -> Arc<RenderImage> {
        Arc::new(RenderImage::new(SmallVec::from_buf([image::Frame::new(
            image::RgbaImage::new(4, 4),
        )])))
    }

    fn swept_ids() -> Vec<usize> {
        begin_frame();
        begin_frame();
        take_unshowable(true, &[])
            .iter()
            .map(|img| img.id.0)
            .collect()
    }

    fn dummy_session() -> SeekPreviewSession {
        let source = PreviewSourceKey {
            file_id: Some(FileId(3)),
            turns: 0,
        };
        // Worker handle is never requested in pure state-machine tests; spawn
        // over a dummy stream or construct via an immediately stopped worker.
        let stream = quill::video_stream::StreamBuffer::new(FileId(3), 1024, "video/mp4");
        stream.cancel();
        let (worker, _rx) =
            SeekThumbWorker::spawn(SeekThumbSource::Stream(stream)).expect("spawn worker");
        SeekPreviewSession::new(source, worker, Task::ready(()))
    }

    #[test]
    fn thumb_cache_eviction_and_drop_retire_owned_images() {
        let mut cache = ThumbCache::new(2);
        let first = test_image();
        let first_id = first.id.0;
        let second = test_image();
        let second_id = second.id.0;
        let third = test_image();
        let third_id = third.id.0;

        cache.insert(0, OwnedImage::new(first));
        cache.insert(250, OwnedImage::new(second));
        // Touch 0 so 250 becomes LRU.
        assert!(cache.get(0).is_some());
        cache.insert(500, OwnedImage::new(third));
        assert_eq!(cache.len(), 2);

        let swept = swept_ids();
        assert!(swept.contains(&second_id), "LRU entry must retire");
        assert!(!swept.contains(&first_id));
        assert!(!swept.contains(&third_id));

        drop(cache);
        let swept_after = swept_ids();
        assert!(swept_after.contains(&first_id));
        assert!(swept_after.contains(&third_id));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn state_transitions_hold_previous_frame_and_drop_stale_deliveries() {
        let mut session = dummy_session();
        let t0 = Instant::now();

        // First hover -> Decoding with no previous frame.
        assert_eq!(
            session.transition_to(PreviewInteraction::Hover, 1000, 1000, true, t0),
            PreviewAction::Decode(1000)
        );
        assert!(session.shown_image().is_none());

        // Deliver frame for 1000 -> Ready.
        let img1 = test_image();
        let id1 = img1.id.0;
        assert_eq!(
            session.apply_delivery(ThumbDelivery {
                bucket_ms: 1000,
                turns: 0,
                outcome: ThumbOutcome::Frame(img1),
            }),
            Ok(true)
        );
        assert_eq!(session.shown_image().map(|i| i.id.0), Some(id1));

        // Scrub to 2000 -> Decoding while holding frame 1000 (zero flicker).
        assert_eq!(
            session.transition_to(PreviewInteraction::Scrub, 2000, 2000, true, t0),
            PreviewAction::Decode(2000)
        );
        assert_eq!(session.shown_image().map(|i| i.id.0), Some(id1));

        // Move fast to 3000 before 2000 lands; then 2000 lands out of order.
        assert_eq!(
            session.transition_to(PreviewInteraction::Scrub, 3000, 3000, true, t0),
            PreviewAction::Decode(3000)
        );
        let img2 = test_image();
        let id2 = img2.id.0;
        assert_eq!(
            session.apply_delivery(ThumbDelivery {
                bucket_ms: 2000,
                turns: 0,
                outcome: ThumbOutcome::Frame(img2),
            }),
            Ok(true)
        );
        // Frame 2000 becomes the holdover while still waiting for 3000.
        assert_eq!(session.shown_image().map(|i| i.id.0), Some(id2));

        // Frame 3000 lands -> Ready.
        let img3 = test_image();
        let id3 = img3.id.0;
        assert_eq!(
            session.apply_delivery(ThumbDelivery {
                bucket_ms: 3000,
                turns: 0,
                outcome: ThumbOutcome::Frame(img3),
            }),
            Ok(true)
        );
        assert_eq!(session.shown_image().map(|i| i.id.0), Some(id3));

        // A stale late frame for an older bucket never clobbers settled Ready.
        let stale = test_image();
        assert_eq!(
            session.apply_delivery(ThumbDelivery {
                bucket_ms: 500,
                turns: 0,
                outcome: ThumbOutcome::Frame(stale),
            }),
            Ok(false)
        );
        assert_eq!(session.shown_image().map(|i| i.id.0), Some(id3));

        // Hovering back to cached 2000 hits cache with NoDecode.
        assert_eq!(
            session.transition_to(PreviewInteraction::Hover, 2000, 2000, true, t0),
            PreviewAction::NoDecode
        );
        assert_eq!(session.shown_image().map(|i| i.id.0), Some(id2));

        // Unbuffered target clears visible image (timestamp pill only).
        assert_eq!(
            session.transition_to(PreviewInteraction::Hover, 9000, 9000, false, t0),
            PreviewAction::NoDecode
        );
        assert!(session.shown_image().is_none());

        // Rotation invalidates cache and hides stale orientation.
        session.invalidate_turns(1);
        assert_eq!(session.cache.len(), 0);
        // Delivery from old rotation (turns = 0) is ignored.
        assert_eq!(
            session.apply_delivery(ThumbDelivery {
                bucket_ms: 1000,
                turns: 0,
                outcome: ThumbOutcome::Frame(test_image()),
            }),
            Ok(false)
        );

        // Fatal error signals Unavailable.
        assert_eq!(
            session.apply_delivery(ThumbDelivery {
                bucket_ms: 1000,
                turns: 1,
                outcome: ThumbOutcome::Unavailable,
            }),
            Err(())
        );
    }
}
